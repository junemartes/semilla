//! [R128-1] The definitions that the MIR text of a body names by reference (design 128).
//!
//! An equal MIR text proves an equal behavior only when each definition that the text names by
//! reference is equal. The check knows these kinds, each from a record of the driver:
//!
//! - a callee: a local function, closure, or coroutine that the body calls or uses as a value
//!   (`callees`), a function of another crate of the workspace (`externals` with a record of the
//!   workspace), and the callee that an instance of a generic body resolves (`inst`), also
//!   through the trait method of a changed impl method;
//! - the drop glue of each type of the workspace that the body drops or gives to generic code
//!   (`gl`, R128-2): its fields that need a drop with their types, and the drop function of its
//!   `Drop` impl, which is also a callee;
//! - the value of each constant item that the text names by its path (`cv`, R64.5-2);
//! - the layout of each type of the workspace that the body reads through code from outside the
//!   workspace (`ly`, R128-9): a size, an alignment, an offset, a transmute.

use std::collections::{BTreeMap, BTreeSet};

use semilla_verify::equiv::{self, Verdict};

/// The scope of the check of one pair of records: the changed bodies (the closure of the step,
/// R84.1-2), the trait method of each impl method, and the rename map of the old side.
pub(crate) struct ReferenceScope<'a, F: Fn(&str) -> String> {
    pub(crate) changed: &'a BTreeSet<String>,
    pub(crate) trait_methods: &'a BTreeMap<String, String>,
    pub(crate) rename: &'a F,
}

/// [R128-1] The definitions that a pair of records names by reference and that change.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Referenced {
    callees: Vec<String>,
    glue: Vec<String>,
    /// [R128-9] The paths of the types of the workspace in each changed layout.
    layouts: Vec<String>,
    constants: Vec<String>,
    /// [R128-4] The way of each changed callee that is not itself a changed body of the start
    /// set to such a body (`k::b → k::c`).
    chains: Vec<String>,
}

impl<F: Fn(&str) -> String> ReferenceScope<'_, F> {
    /// The changed definitions of two records (the old record first).
    pub(crate) fn changed_of(&self, a: &semilla_normal::BodyRecord, b: &semilla_normal::BodyRecord) -> Referenced {
        Referenced {
            callees: self.callees(a, b),
            glue: self.glue(a, b),
            layouts: self.layouts(a, b),
            constants: super::changed_consts(Some(&a.cv), Some(&b.cv))
                .into_iter()
                .map(|(path, _, _)| path)
                .collect(),
            chains: Vec::new(),
        }
    }

    /// The changed callees of a pair of records (design 61.10, defect 1): each callee of the two
    /// bodies that is in the set of the changed bodies, also through an instance and through the
    /// trait method of a changed impl method. [R128-1] A callee in another crate of the
    /// workspace and the drop function of a glue are callees too.
    fn callees(&self, a: &semilla_normal::BodyRecord, b: &semilla_normal::BodyRecord) -> Vec<String> {
        let old = [(a, true), (b, false)];
        let found: BTreeSet<String> = old
            .into_iter()
            .flat_map(|(record, old)| {
                Self::named(record)
                    .into_iter()
                    .map(move |callee| if old { (self.rename)(callee) } else { callee.to_string() })
            })
            .flat_map(|callee| {
                self.as_changed(
                    callee,
                    [&b.name, &(self.rename)(&a.name)],
                    !a.indirect.is_empty() || !b.indirect.is_empty(),
                )
            })
            .collect();
        found.into_iter().collect()
    }

    /// The names of the bodies that a record calls or uses: [`calls`], and the generic body and
    /// each resolved callee of each instance.
    fn named(record: &semilla_normal::BodyRecord) -> Vec<&str> {
        let instances = record
            .inst
            .iter()
            .flat_map(|instance| std::iter::once(instance.g.as_str()).chain(instance.c.iter().map(|(_, resolved)| resolved.as_str())));
        calls(record).into_iter().chain(instances).collect()
    }

    /// The changed bodies of one callee: the callee, and each impl method of the set whose trait
    /// method is the callee. The body itself (`own`, its new and its old name) is no impl method
    /// of its own call: a call of its own trait method through a type parameter is a recursion,
    /// and it changes nothing that the other names do not change. [R148-2] Only a body with a
    /// call that the compiler does not resolve (`open`) reaches the impl methods: each other call
    /// names its instance.
    fn as_changed(&self, callee: String, own: [&String; 2], open: bool) -> Vec<String> {
        let methods = self
            .trait_methods
            .iter()
            .filter(|(method, of)| open && **of == callee && self.changed.contains(*method) && !own.contains(method))
            .map(|(method, _)| method.clone())
            .collect::<Vec<_>>();
        let found = self.changed.contains(&callee).then_some(callee);
        found.into_iter().chain(methods).collect()
    }

    /// [R128-2] The types whose drop glue differs between two records: a type with other parts
    /// or another drop function, or a type in the list of one record only. The path of the
    /// definition of each type, one time.
    fn glue(&self, a: &semilla_normal::BodyRecord, b: &semilla_normal::BodyRecord) -> Vec<String> {
        let old: BTreeMap<String, (String, Option<String>, Vec<String>)> = a
            .glue
            .iter()
            .map(|glue| {
                let parts = glue.p.iter().map(|part| (self.rename)(part)).collect();
                (
                    (self.rename)(&glue.t),
                    ((self.rename)(&glue.a), glue.d.as_deref().map(self.rename), parts),
                )
            })
            .collect();
        let new: BTreeMap<String, (String, Option<String>, Vec<String>)> = b
            .glue
            .iter()
            .map(|glue| (glue.t.clone(), (glue.a.clone(), glue.d.clone(), glue.p.clone())))
            .collect();
        let differs = |key: &String| old.get(key) != new.get(key);
        let paths: BTreeSet<String> = old
            .keys()
            .chain(new.keys())
            .filter(|key| differs(key))
            .filter_map(|key| new.get(key).or_else(|| old.get(key)).map(|(path, _, _)| path.clone()))
            .collect();
        paths.into_iter().collect()
    }
}

impl<F: Fn(&str) -> String> ReferenceScope<'_, F> {
    /// [R128-9] The types of the workspace in each layout that differs between two records: a
    /// type with another digest, or a type in the list of one record only. Each path one time.
    fn layouts(&self, a: &semilla_normal::BodyRecord, b: &semilla_normal::BodyRecord) -> Vec<String> {
        let old = layout_key(a, self.rename);
        let new = layout_key(b, str::to_string);
        let paths: BTreeSet<String> = old.symmetric_difference(&new).flat_map(|(_, paths, _)| paths.iter().cloned()).collect();
        paths.into_iter().collect()
    }
}

/// [R128-9] The layouts of a record in a form to compare: the type, the paths of the types of
/// the workspace in it, and the digest, each name through a map of the names.
pub(crate) fn layout_key(record: &semilla_normal::BodyRecord, map: impl Fn(&str) -> String) -> BTreeSet<(String, Vec<String>, String)> {
    record
        .layouts
        .iter()
        .map(|layout| (map(&layout.t), layout.a.iter().map(|path| map(path)).collect(), layout.l.clone()))
        .collect()
}

/// [R128-1] The bodies that a record calls with no instance between: its callees, its calls into
/// another crate (a name of the workspace has a record, the others are no body of the workspace),
/// and the drop function of each glue. [R128-6] And each body of the workspace that code from
/// outside the workspace runs for the record (`lib`).
pub(crate) fn calls(record: &semilla_normal::BodyRecord) -> Vec<&str> {
    record
        .callees
        .iter()
        .map(String::as_str)
        .chain(record.externals.iter().map(|call| call.path.as_str()))
        .chain(record.glue.iter().filter_map(|glue| glue.d.as_deref()))
        .chain(record.lib.iter().map(String::as_str))
        .collect()
}

/// [R128-2] The glue of a record in a form to compare: the type, the drop function, and the parts,
/// each through a map of the names.
pub(crate) fn glue_key(record: &semilla_normal::BodyRecord, map: impl Fn(&str) -> String) -> BTreeSet<(String, Option<String>, Vec<String>)> {
    record
        .glue
        .iter()
        .map(|glue| (map(&glue.t), glue.d.as_deref().map(&map), glue.p.iter().map(|part| map(part)).collect()))
        .collect()
}

impl Referenced {
    /// [R128-4] Adds the way of each changed callee to a changed body of the start set: the
    /// reverse walk of the closure (R84.1-2) gives each body the callee through which it reached
    /// the body first. A callee of the start set has no way. A visited set ends a cycle.
    pub(crate) fn with_chains(mut self, toward: &BTreeMap<String, String>) -> Referenced {
        self.chains = self
            .callees
            .iter()
            .filter(|callee| toward.contains_key(*callee))
            .map(|callee| {
                let mut seen: BTreeSet<&str> = BTreeSet::new();
                let way: Vec<&str> = std::iter::successors(Some(callee.as_str()), |last| toward.get(*last).map(String::as_str))
                    .take_while(|name| seen.insert(name))
                    .collect();
                way.join(" → ")
            })
            .collect();
        self
    }

    /// True when no definition that the records name changes.
    pub(crate) fn is_empty(&self) -> bool {
        self.callees.is_empty() && self.glue.is_empty() && self.layouts.is_empty() && self.constants.is_empty()
    }

    /// [R128-1] The verdict of two equal MIR texts: "equal MIR" when no named definition
    /// changes, else "MIR changes" with each kind that changes, in one text (the callees, the
    /// drop glue, the layouts, the constants).
    pub(crate) fn verdict(&self) -> Verdict {
        if self.is_empty() {
            return Verdict::Equivalent("equal MIR".into());
        }
        let quoted = |list: &[String]| list.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
        let parts: Vec<String> = [
            (equiv::CHANGED_CALLEE, &self.callees),
            (equiv::CHANGED_GLUE, &self.glue),
            (equiv::CHANGED_LAYOUT, &self.layouts),
            (equiv::CHANGED_CONSTANT, &self.constants),
            (equiv::CHANGED_CHAIN, &self.chains),
        ]
        .into_iter()
        .filter(|(_, list)| !list.is_empty())
        .map(|(words, list)| format!("{words}{}", quoted(list)))
        .collect();
        Verdict::MirChanges(format!("{}{}", equiv::SAME_TEXT, parts.join("; ")))
    }
}

#[cfg(test)]
#[path = "oracle_refs_tests.rs"]
mod tests;
