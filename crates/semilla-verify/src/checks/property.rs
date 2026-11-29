//! The property claims (design section 21.4): facts about the code after the step.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::{Claim, ClaimStatus};

use super::{
    Context, LiveCall, Outcome, calls_allow, calls_entries, calls_heads, is_panic_call, item_index_sites, item_panic_sites, last_segment, live_call,
    module_path, reach, sure_call,
};
use crate::ExprOracle;
use crate::scope::Scope;

/// The body facts of the items after the step.
type Facts = BTreeMap<String, crate::ItemFacts>;

/// The first five entries of a list, and the count of the others.
fn short_list(found: &[String]) -> String {
    let mut text = found.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    if found.len() > 5 {
        let _ = write!(text, ", and {} more", found.len() - 5);
    }
    text
}

/// The short list of the paths with the code marks.
fn quoted(found: &[String]) -> String {
    short_list(&found.iter().map(|path| format!("`{path}`")).collect::<Vec<_>>())
}

/// The item of a site text (`ITEM/PATH`, with or without the code marks).
fn site_item(site: &str) -> String {
    site.trim_matches('`').split('/').next().unwrap_or_default().to_string()
}

/// The path of an attribute text, with no spaces: `test`, `tokio::test`, `cfg_attr`.
fn attr_path(attr: &str) -> String {
    let inner = attr.trim_start_matches('#').trim_start().trim_start_matches('[');
    inner.split(['(', ']', '=']).next().unwrap_or("").replace(' ', "")
}

/// True for a function with a test attribute.
fn has_test_attr(item: &semilla_syntax::Item) -> bool {
    item.kind == semilla_syntax::ItemKind::Fn && item.attrs.iter().any(|attr| attr_path(attr).rsplit("::").next() == Some("test"))
}

/// `calls-only`: each path of the printed name (the type and the trait of
/// `<T as Trait>::f`, or the path of the function) must be below an allowed entry.
/// The printed path can be a re-export (`std::iter::Iterator::sum` is a function of
/// `core`). An entry can name the one path or the other: they are the same function.
fn allows(entries: &[String], printed: &str, def: &str) -> bool {
    calls_allow(entries, printed) || (!def.is_empty() && calls_allow(entries, def))
}

/// The property claims (design section 21.4): facts about the code after the step.
pub(super) fn check_property(context: &Context<'_, impl ExprOracle + ?Sized>, claim: &Claim) -> Outcome {
    let at = claim.at.as_ref().unwrap();
    if !at.path.is_empty() {
        return Outcome::malformed(format!("`{}` is a claim on an item; use the item anchor `{}`", claim.op, at.item));
    }
    let Some(item) = context.after.items.get(&at.item) else {
        return Outcome::malformed(format!(
            "no item `{}` after the step{}",
            at.item,
            crate::name_hint(&at.item, context.after)
        ));
    };
    if item.body.is_none() {
        return Outcome::malformed(format!("`{}` is not a function", at.item));
    }
    let reached = reach(context.calls, &at.item);
    // The scope of the property (design 25): each local body that can run, with the trait
    // impls and the `Drop` impls that the code of another crate runs.
    let found = context
        .facts
        .map(|facts| (facts, crate::scope::scope(&at.item, &reached, facts, context.after)));
    let property = Property {
        context,
        claim,
        item: &at.item,
        reached,
        found,
    };
    match claim.op.as_str() {
        "no-unsafe" => property.no_unsafe(),
        "no-panic" => property.no_panic(),
        "tested-by" => property.tested_by(),
        "no-io" | "calls-only" => property.no_io(),
        other => Outcome::malformed(format!("the verifier has no checker for `{other}`")),
    }
}

/// The external calls and the `std` drops that a `no-io` or a `calls-only` claim does not
/// allow.
struct Outside {
    bad: Vec<String>,
    /// `no-io`: the calls to crates that are not the standard library.
    unknown: Vec<String>,
    /// `calls-only`: the entries that cover the calls and the drops outside the list.
    missing: Option<BTreeSet<String>>,
}

/// A property claim on a function, with the items that it reaches.
struct Property<'c, 'a, E: ExprOracle + ?Sized> {
    context: &'c Context<'a, E>,
    claim: &'c Claim,
    /// The function of the claim.
    item: &'c str,
    reached: BTreeSet<String>,
    found: Option<(&'a Facts, Scope)>,
}

impl<E: ExprOracle + ?Sized> Property<'_, '_, E> {
    /// The items of the scope, or the reached items with no MIR facts.
    fn items(&self) -> &BTreeSet<String> {
        self.found.as_ref().map_or(&self.reached, |(_, scope)| &scope.items)
    }

    /// The routes from the item of the claim to the first three items with a site (batch 7b,
    /// part 6). An item of the claim itself has no route.
    fn routes(&self, items: &[String]) -> String {
        let at = self.item;
        let mut shown: Vec<&String> = Vec::new();
        for item in items.iter().filter(|item| **item != at) {
            if !shown.contains(&item) && shown.len() < 3 {
                shown.push(item);
            }
        }
        shown
            .iter()
            .map(|item| {
                let route = match &self.found {
                    Some((_, scope)) => scope.route(at, self.context.calls, item),
                    None => crate::scope::call_route(self.context.calls, at, item).map_or_else(
                        || format!("`{at}` → … → `{item}`"),
                        |route| route.iter().map(|item| format!("`{item}`")).collect::<Vec<_>>().join(" → "),
                    ),
                };
                (item, route)
            })
            .fold(String::new(), |mut out, (item, route)| {
                let _ = write!(out, "; the route to `{item}`: {route}");
                out
            })
    }

    /// `no-unsafe`: no `unsafe` in the local code that can run.
    fn no_unsafe(&self) -> Outcome {
        let after = self.context.after;
        let unsafe_in = |items: &BTreeSet<String>| -> Vec<String> {
            items
                .iter()
                .filter_map(|path| after.items.get(path))
                .filter(|item| crate::hints::words(&item.text).contains(&"unsafe"))
                .map(|item| item.path.clone())
                .collect()
        };
        let bad = unsafe_in(self.items());
        if !bad.is_empty() {
            return Outcome::refuted(format!("unsafe code in {}", short_list(&bad)));
        }
        let Some((facts, scope)) = &self.found else {
            return Outcome::new(ClaimStatus::Pending {
                reason: "the trait impls and the `Drop` impls that can run come from the MIR in phase 2".into(),
            });
        };
        let mut outcome = Outcome::verified(if scope.gaps.is_empty() { "mir" } else { "partial" }, Vec::new());
        outcome.after = Some(format!(
            "no `unsafe` in the local code that can run; {}; Semilla does not look for `unsafe` in the code of other crates",
            scope.text(facts, &[])
        ));
        outcome
    }

    /// `no-panic`: no explicit panic, no MIR assert, and no call to another crate.
    fn no_panic(&self) -> Outcome {
        if let Some(outcome) = self.explicit_panics() {
            return outcome;
        }
        // The implicit panic sites are MIR `Assert` terminators: a division, an index, an
        // overflow check. They come from phase 2.
        let Some((facts, scope)) = &self.found else {
            return Outcome::new(ClaimStatus::Pending {
                reason: "the implicit panic sites (division, bounds, overflow) come from the MIR in phase 2".into(),
            });
        };
        if let Some(outcome) = self.implicit_panics(facts, scope) {
            return outcome;
        }
        panic_free(facts, scope)
    }

    /// The refutation for the explicit panic sites of the syntax, if there is one.
    fn explicit_panics(&self) -> Option<Outcome> {
        let after = self.context.after;
        let explicit: Vec<String> = self
            .items()
            .iter()
            .filter_map(|path| after.items.get(path))
            .flat_map(item_panic_sites)
            .collect();
        let index_sites: BTreeSet<String> = self
            .items()
            .iter()
            .filter_map(|path| after.items.get(path))
            .flat_map(item_index_sites)
            .collect();
        if explicit.is_empty() {
            return None;
        }
        // An index is not an explicit panic: the panic comes from the bounds check
        // (batch 6b, part 4). The text names the two kinds.
        let (index, plain): (Vec<String>, Vec<String>) = explicit.into_iter().partition(|site| index_sites.contains(site));
        let mut parts = Vec::new();
        if !plain.is_empty() {
            parts.push(format!("explicit panic sites: {}", short_list(&plain)));
        }
        if !index.is_empty() {
            parts.push(format!("index panic sites (an index out of bounds): {}", short_list(&index)));
        }
        let items: Vec<String> = plain.iter().chain(&index).map(|site| site_item(site)).collect();
        Some(Outcome::refuted(format!("{}{}", parts.join("; "), self.routes(&items))))
    }

    /// The refutation for the implicit panic sites of the MIR, if there is one.
    fn implicit_panics(&self, facts: &Facts, scope: &Scope) -> Option<Outcome> {
        let mut sites: Vec<String> = Vec::new();
        let mut site_items: Vec<String> = Vec::new();
        for item in &scope.items {
            let Some(item_facts) = facts.get(item) else { continue };
            let calls = item_facts
                .externals
                .iter()
                .filter(|path| is_panic_call(path))
                .map(|path| format!("a call to `{path}`"));
            for kind in item_facts.panics.iter().cloned().chain(calls) {
                // A body can be in more than one target (the lib and its test build).
                let site = format!("{kind} {}", scope.place(item));
                if !sites.contains(&site) {
                    sites.push(site);
                    site_items.push(item.clone());
                }
            }
        }
        if sites.is_empty() {
            return None;
        }
        let overflow = sites.iter().any(|site| site.starts_with("overflow"));
        let note = if overflow {
            " (the checked build is the dev profile of the tree: it has overflow checks)"
        } else {
            ""
        };
        Some(Outcome::refuted(format!(
            "implicit panic sites: {}{note}{}",
            short_list(&sites),
            self.routes(&site_items)
        )))
    }

    /// `tested-by`: the named test calls the function on each path from its start to its
    /// normal return.
    fn tested_by(&self) -> Outcome {
        let context = self.context;
        let path = match self.test_path() {
            Ok(path) => path,
            Err(outcome) => return *outcome,
        };
        // A2 (trial 3, A10): the named function must be a test that runs: it has `#[test]`
        // (or a test attribute of a test framework) and no `#[ignore]`. A helper function in
        // a test module is not a test.
        let Some(item) = context.after.items.get(&path).filter(|i| i.kind == semilla_syntax::ItemKind::Fn) else {
            return Outcome::malformed(format!("`{path}` is not a test: it is not a function"));
        };
        if !has_test_attr(item) {
            return Outcome::malformed(format!(
                "`{path}` is not a test: it has no `#[test]` attribute, so `cargo test` does not run it"
            ));
        }
        if item
            .attrs
            .iter()
            .any(|attr| attr_path(attr) == "ignore" || (attr_path(attr) == "cfg_attr" && attr.contains("ignore")))
        {
            return Outcome::malformed(format!(
                "the test `{path}` has `#[ignore]`, so it does not run; remove `#[ignore]`, or name a test that runs"
            ));
        }
        let in_syntax = reach(context.calls, &path).contains(self.item);
        // 5f, A2: the call must be in code that the test can reach. The MIR of the test
        // gives the calls in the blocks that the start block reaches after the constant
        // conditions fold (`if false { f() }` has no such call).
        let Some(facts) = context.facts else {
            if !in_syntax {
                return Outcome::refuted(format!("the test `{path}` does not call `{}`", self.item));
            }
            return Outcome::new(ClaimStatus::Pending {
                reason: "the reachable calls of the test come from the MIR in the background check (phase 2)".into(),
            });
        };
        self.live_outcome(facts, &path, item, in_syntax)
    }

    /// The full path of the test of a `tested-by` claim: the path, or a last name of one test.
    fn test_path(&self) -> Result<String, Box<Outcome>> {
        let after = self.context.after;
        let test = self.claim.arg_str("test").unwrap();
        if after.items.contains_key(test) {
            return Ok(test.to_string());
        }
        // A last name: one test of the same crate with that name, or one test of the
        // workspace with that name (trial 4, D10).
        let krate = self.item.split("::").next().unwrap_or("");
        let named: Vec<&String> = after
            .items
            .values()
            .filter(|i| has_test_attr(i) && last_segment(&i.path) == test)
            .map(|i| &i.path)
            .collect();
        let local: Vec<&String> = named.iter().copied().filter(|path| path.starts_with(&format!("{krate}::"))).collect();
        match (local.as_slice(), named.as_slice()) {
            ([one], _) | (_, [one]) => Ok((*one).clone()),
            (_, []) => Err(Box::new(Outcome::malformed(format!("no test `{test}` in the workspace after the step")))),
            _ => Err(Box::new(Outcome::malformed(format!(
                "more than one test is named `{test}`: {}. Use the full path",
                quoted(&named.iter().map(|path| (*path).clone()).collect::<Vec<_>>())
            )))),
        }
    }

    /// The result of a `tested-by` claim from the reachable calls of the MIR of the test.
    fn live_outcome(&self, facts: &Facts, path: &str, item: &semilla_syntax::Item, in_syntax: bool) -> Outcome {
        let target = self.item;
        match live_call(facts, path, target) {
            // 5w, part C: `verified` only if each path of the test from its start to its
            // normal return has the call. A call under a condition, in a loop, or after
            // an early return is a reachable call that a run of the test can miss.
            LiveCall::Found if sure_call(facts, path, target, None, &mut None) => {
                // 5y, A4: an end of the process that is not a panic is an end of the test.
                // In a `#[should_panic]` test, a panic is an end too.
                let should_panic = item
                    .attrs
                    .iter()
                    .any(|attr| attr_path(attr) == "should_panic" || (attr_path(attr) == "cfg_attr" && attr.contains("should_panic")));
                let mut cause = None;
                if !sure_call(facts, path, target, Some(should_panic), &mut cause) {
                    let cause = cause.unwrap_or_else(|| "the test can end before the call".to_string());
                    let mut outcome = Outcome::verified("partial", Vec::new());
                    outcome.after = Some(format!(
                        "only partly verified: the test `{path}` calls `{target}` on each path from its start to its normal return, but {cause}. Semilla did not prove that the test runs the call."
                    ));
                    return outcome;
                }
                let mut outcome = Outcome::verified("mir", Vec::new());
                outcome.after = Some(format!(
                    "the test `{path}` calls `{target}` on each path from its start to its normal return. Semilla does not run the test and does not check what the test asserts."
                ));
                outcome
            }
            LiveCall::Found => {
                let mut outcome = Outcome::verified("partial", Vec::new());
                outcome.after = Some(format!(
                    "only partly verified: the test `{path}` has a reachable call to `{target}`, but not on each path from its start to its normal return (the call is under a condition, in a loop, after an early return, or in a closure that a different function calls). Semilla did not prove that the test runs the call. Semilla does not run the test and does not check what the test asserts."
                ));
                outcome
            }
            LiveCall::NoTest => Outcome::refuted(format!(
                "the compiler gives no body for the test `{path}` (a condition such as `#[cfg(…)]` can remove it), so Semilla cannot show a reachable call to `{target}`"
            )),
            LiveCall::Dead => Outcome::refuted(format!("the test `{path}` has a call to `{target}` only in code that cannot run")),
            LiveCall::None if in_syntax => Outcome::refuted(format!(
                "the test `{path}` has no reachable direct call to `{target}`. Semilla follows the direct calls and the closures of the test. It does not follow a call through a trait object or a function pointer"
            )),
            LiveCall::None => Outcome::refuted(format!("the test `{path}` does not call `{target}`")),
        }
    }

    /// `no-io` and `calls-only`: the external calls of the code that can run.
    fn no_io(&self) -> Outcome {
        let claim = self.claim;
        let allowed = match self.allowed_entries() {
            Ok(allowed) => allowed,
            Err(outcome) => return *outcome,
        };
        let Some((facts, scope)) = &self.found else {
            return Outcome::new(ClaimStatus::Pending {
                reason: "the external calls come from the MIR in the background check (phase 2)".into(),
            });
        };
        let outside = self.outside(scope, &allowed);
        if !outside.bad.is_empty() && claim.op == "calls-only" {
            let mut outcome = Outcome::refuted(format!(
                "external calls outside the list of `calls`: {} (calls to `core` and `alloc` are always allowed)",
                short_list(&outside.bad)
            ));
            if let Some(complete) = complete_calls(scope, &allowed, outside.missing) {
                outcome.complete_calls = complete;
            }
            return outcome;
        }
        if !outside.bad.is_empty() {
            return Outcome::refuted(format!(
                "external calls: {} (a function of `std` outside the allow list of modules counts as I/O)",
                short_list(&outside.bad)
            ));
        }
        let unknown = outside.unknown;
        let mut more = Vec::new();
        if !unknown.is_empty() {
            more.push(format!(
                "{} call(s) to crates that are not the standard library: {}",
                unknown.len(),
                quoted(&unknown)
            ));
        }
        let partial = !more.is_empty() || !scope.gaps.is_empty();
        let mut outcome = Outcome::verified(if partial { "partial" } else { "mir" }, Vec::new());
        let what = if claim.op == "no-io" {
            "no call to an I/O, process, network, or environment API in the code that can run (`core` and `alloc` do no I/O; `std` has an allow list of modules)"
        } else {
            "each call to another crate is below an allowed path; calls to `core` and `alloc` are always allowed"
        };
        outcome.after = Some(format!("{what}; {}", scope.text(facts, &more)));
        outcome
    }

    /// A4: each entry of `calls` is a path of full segments. An empty entry or an entry
    /// that is not a path allows nothing clear: the claim is malformed. A `no-io` claim has
    /// no entry.
    fn allowed_entries(&self) -> Result<Vec<String>, Box<Outcome>> {
        let claim = self.claim;
        let mut allowed: Vec<String> = Vec::new();
        if claim.op != "calls-only" {
            return Ok(allowed);
        }
        let entries: Vec<String> = match claim.args.get("calls") {
            Some(serde_json::Value::Array(values)) => values
                .iter()
                .map(|value| value.as_str().map_or_else(|| value.to_string(), str::to_string))
                .collect(),
            Some(serde_json::Value::String(value)) => value.split(',').map(|part| part.trim().to_string()).collect(),
            Some(other) => vec![other.to_string()],
            None => Vec::new(),
        };
        for entry in entries {
            let path = entry.strip_suffix("::").unwrap_or(&entry);
            let valid = !path.is_empty()
                && path.split("::").all(|segment| {
                    !segment.is_empty()
                        && !segment.starts_with(|c: char| c.is_ascii_digit())
                        && segment.chars().all(|c| c.is_alphanumeric() || c == '_')
                });
            if !valid {
                return Err(Box::new(Outcome::malformed(format!(
                    "the entry `{entry}` of `calls` is not a path. Each entry is a path of full segments, for example `core` or `std::iter`. It allows the path itself and each path below it."
                ))));
            }
            allowed.push(path.to_string());
        }
        Ok(allowed)
    }

    /// The external calls and the `std` drops of the scope that the claim does not allow.
    fn outside(&self, scope: &Scope, allowed: &[String]) -> Outside {
        let calls_only = self.claim.op == "calls-only";
        let mut outside = Outside {
            bad: Vec::new(),
            unknown: Vec::new(),
            missing: Some(BTreeSet::new()),
        };
        for (printed, (krate, def, item)) in &scope.externals {
            if calls_only {
                // `core` and `alloc` are always allowed (design 26.3). The crate that defines
                // the function decides, as for `no-io`: a re-export in `std` changes nothing.
                if matches!(krate.as_str(), "core" | "alloc") {
                    continue;
                }
                if !allows(allowed, printed, def) {
                    outside.bad.push(format!("`{printed}` {}", scope.place(item)));
                    let entries = calls_entries(printed);
                    match (&mut outside.missing, entries.is_empty()) {
                        (Some(missing), false) => missing.extend(entries),
                        _ => outside.missing = None,
                    }
                }
                continue;
            }
            match crate::scope::io_class(krate, def) {
                crate::scope::Io::No => {}
                crate::scope::Io::Yes => outside.bad.push(format!("`{printed}` {}", scope.place(item))),
                crate::scope::Io::NotExamined => outside.unknown.push(printed.clone()),
            }
        }
        // A drop of a value of a `std` type runs the code of `std`: a `File` closes.
        for (ty, item) in &scope.std_drops {
            let fine = if calls_only {
                allowed.iter().any(|entry| crate::scope::has_prefix(ty, entry))
            } else {
                crate::scope::io_class("std", ty) == crate::scope::Io::No
            };
            if !fine {
                // D9: a type that only a call gives to generic code has the call as its
                // cause. The body does not drop a value of it.
                match scope.std_drop_calls.get(ty).filter(|_| !scope.std_drop_real.contains(ty)) {
                    Some((call, item)) => outside.bad.push(format!("a call of `{call}` with the type `{ty}` {} (the call can run the code of this type of `std`: a trait impl or the destructor)", scope.place(item))),
                    None => outside.bad.push(format!("a drop of a value of `{ty}` {}", scope.place(item))),
                }
                if let Some(missing) = &mut outside.missing {
                    missing.insert(module_path(ty, false));
                }
            }
        }
        outside
    }
}

/// The result of a `no-panic` claim with no panic site in the local code.
fn panic_free(facts: &Facts, scope: &Scope) -> Outcome {
    // A function of another crate can panic. Semilla does not examine it.
    // The source has the name `std::hint::black_box`. The MIR has the intrinsic that
    // the function calls. The text shows the name of the source (batch 5w, D6).
    let source_name = |path: &String| match path.as_str() {
        "std::intrinsics::black_box" => "std::hint::black_box".to_string(),
        "core::intrinsics::black_box" => "core::hint::black_box".to_string(),
        _ => path.clone(),
    };
    let externals: Vec<String> = scope.externals.keys().map(source_name).collect::<BTreeSet<_>>().into_iter().collect();
    let mut more = Vec::new();
    if !externals.is_empty() {
        more.push(format!(
            "{} call(s) to other crates, and they can panic: {}",
            externals.len(),
            quoted(&externals)
        ));
    }
    if !scope.std_drops.is_empty() {
        more.push(format!(
            "the destructors of {}",
            quoted(&scope.std_drops.keys().cloned().collect::<Vec<_>>())
        ));
    }
    let partial = !more.is_empty() || !scope.gaps.is_empty();
    let mut outcome = Outcome::verified(if partial { "partial" } else { "mir" }, Vec::new());
    let start = if partial {
        "only partly verified: no panic site in the local code that can run"
    } else {
        "no panic site in the code that can run: no explicit panic, no MIR assert (division, bounds, overflow in the dev build), and no call to another crate"
    };
    outcome.after = Some(format!("{start}; {}", scope.text(facts, &more)));
    outcome
}

/// The complete list of a refuted `calls-only` claim: the entries of the claim, and the
/// missing entries. An entry below another entry adds nothing. The list must pass the same
/// check as a list of the agent: if it does not, Semilla gives no list (`None`).
fn complete_calls(scope: &Scope, allowed: &[String], missing: Option<BTreeSet<String>>) -> Option<Vec<String>> {
    let mut complete = allowed.to_vec();
    complete.extend(missing.unwrap_or_default());
    let all = complete.clone();
    let mut seen = BTreeSet::new();
    complete.retain(|entry| seen.insert(entry.clone()) && !all.iter().any(|other| other != entry && crate::scope::has_prefix(entry, other)));
    // An entry that covers no call and no drop adds nothing (batch 5l, B2): an
    // entry of the agent for code that the function does not call, or for `core`.
    complete.retain(|entry| {
        let covers = |path: &str| calls_heads(path).iter().any(|head| crate::scope::has_prefix(head, entry));
        scope
            .externals
            .iter()
            .any(|(printed, (krate, def, _))| !matches!(krate.as_str(), "core" | "alloc") && (covers(printed) || covers(def)))
            || scope.std_drops.keys().any(|ty| crate::scope::has_prefix(ty, entry))
    });
    let covers = scope
        .externals
        .iter()
        .all(|(printed, (krate, def, _))| matches!(krate.as_str(), "core" | "alloc") || allows(&complete, printed, def))
        && scope
            .std_drops
            .keys()
            .all(|ty| complete.iter().any(|entry| crate::scope::has_prefix(ty, entry)));
    covers.then_some(complete)
}
