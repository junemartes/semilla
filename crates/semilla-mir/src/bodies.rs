//! The records of the local bodies of a crate at one level.

use std::collections::{HashMap, HashSet};

use rustc_public::mir::Body;
use rustc_public::{CrateDef, CrateItem};

use crate::{
    BodyRecord, Level, Line, add_forms, add_reach, bodykey, config, config_record, failed_record, generics_text, guarded, harness, harness_record,
    inline, inline_candidates, item_body, parts, print, record, test_crate_path, twins,
};

/// At N3, a body without an inlined call gets no record: its N3 body is its N2 body, and the
/// compare uses the N2 record of the same target and name.
pub(crate) fn collect_bodies(level: Level, target: &str) -> Vec<Line> {
    // The printer needs the source of each constant that is not configuration-free.
    if parts::timed(parts::Part::Items, || guarded(|| rustc_middle::ty::tls::with(config::note_local_bodies))).is_none() {
        return vec![Line::full(failed_record(
            "the driver failed to read the constants".to_string(),
            level,
            target,
        ))];
    }
    // [R93.3-1] The keys of the store of Semilla: only at N0, and only if Semilla gives them.
    let keys = if level == Level::N0 {
        parts::timed(parts::Part::Key, || {
            rustc_middle::ty::tls::with(|tcx| bodykey::Keys::of(tcx, level.name()))
        })
    } else {
        None
    };
    let bodies: Vec<(CrateItem, Body)> = parts::timed(parts::Part::Items, rustc_public::all_local_items)
        .into_iter()
        .filter_map(|item| {
            parts::timed(parts::Part::Mir, || guarded(|| item_body(item)))
                .flatten()
                .map(|body| (item, body))
        })
        .collect();
    // The `main` function of the test harness (see `harness.rs`). A failure of the test must not
    // hide a body: then the item keeps its def path and its full text.
    let harness: HashSet<rustc_public::DefId> = bodies
        .iter()
        .map(|(item, _)| item.def_id())
        .filter(|def| guarded(|| harness::is_harness_main(*def)).unwrap_or(false))
        .collect();
    let callees = if level == Level::N3 {
        guarded(|| inline_candidates(&bodies, &harness))
    } else {
        None
    };
    let literal = literal_lines(&bodies, level, target);
    let twins = guarded(|| rustc_middle::ty::tls::with(twins::Twins::of));
    let records = Records {
        level,
        target,
        keys,
        harness,
        callees,
        twins,
    };
    bodies
        .iter()
        .filter_map(|(item, body)| records.line(*item, body))
        .chain(literal)
        .collect()
}

/// A constant with a literal initializer has no MIR body. If the literal comes from the build
/// configuration, the constant gets a record that names its source.
fn literal_lines(bodies: &[(CrateItem, Body)], level: Level, target: &str) -> Vec<Line> {
    let known: HashSet<String> = bodies.iter().map(|(item, _)| item.name()).collect();
    if level == Level::N3 {
        return Vec::new();
    }
    guarded(|| {
        rustc_middle::ty::tls::with(|tcx| {
            config::literal_constants(tcx)
                .into_iter()
                .filter(|(name, _, _)| !known.contains(name))
                .map(|(name, identity, span)| Line::full(config_record(name, identity, rustc_public::rustc_internal::stable(span), level, target)))
                .collect()
        })
    })
    .unwrap_or_default()
}

/// The facts of the crate that the record of each body reads.
struct Records<'a> {
    level: Level,
    target: &'a str,
    keys: Option<bodykey::Keys>,
    /// The `main` functions of the test harness.
    harness: HashSet<rustc_public::DefId>,
    /// At N3: the callees that the records inline.
    callees: Option<HashMap<String, Body>>,
    /// [R112.1-3] The items that an attribute macro makes next to an item with the same path.
    /// `None`: the driver cannot list them, and each record keeps the name of its def path.
    twins: Option<twins::Twins>,
}

impl Records<'_> {
    /// The line of one body. `None`: the body has no record at this level.
    fn line(&self, item: CrateItem, body: &Body) -> Option<Line> {
        let (level, target) = (self.level, self.target);
        if self.harness.contains(&item.def_id()) {
            let name = guarded(harness::record_name).unwrap_or_else(|| format!("{}::{{test-harness-main}}", item.name()));
            // The harness has no N3 record: the compare uses its N2 record.
            if level == Level::N3 {
                return None;
            }
            return Some(Line::full(
                guarded(|| harness_record(name.clone(), body, level, target)).unwrap_or_else(|| failed_record(name, level, target)),
            ));
        }
        let name = item.name();
        // The descriptor of a `#[test]` function: its text names the crate `test` by one path
        // in each tree.
        let test_crate = guarded(|| test_crate_path(item)).flatten();
        guarded(|| {
            // The printer reads the constants of this body.
            let _reader =
                rustc_middle::ty::tls::with(|tcx| config::Reader::set(rustc_public::rustc_internal::internal(tcx, item.def_id()).as_local()));
            match &self.callees {
                Some(callees) => self.inlined_line(callees, item, body, &name),
                None => self.plain_line(item, body, &name, test_crate.as_ref()),
            }
        })
        .unwrap_or_else(|| Some(Line::full(failed_record(name, level, target))))
        .map(|line| with_test_crate(line, test_crate.as_ref()))
        .map(|line| self.renamed(item, line))
    }

    /// [R112.1-3] The line of a body of an item that an attribute macro makes, with its new
    /// names. Each other line stays.
    fn renamed(&self, item: CrateItem, line: Line) -> Line {
        let Line::Full(found, key) = line else { return line };
        let rename = self.twins.as_ref().and_then(|twins| {
            guarded(|| {
                rustc_middle::ty::tls::with(|tcx| {
                    let def = rustc_public::rustc_internal::internal(tcx, item.def_id());
                    twins.rename(tcx, def, |root| CrateItem(rustc_public::rustc_internal::stable(root)).name())
                })
            })
            .flatten()
        });
        match rename {
            Some(rename) => Line::Renamed(found, key, rename),
            None => Line::Full(found, key),
        }
    }

    /// The line of a body with no inlined call: a pointer to a known record, or a full record.
    fn plain_line(&self, item: CrateItem, body: &Body, name: &str, test_crate: Option<&String>) -> Option<Line> {
        let level = self.level;
        if level == Level::N3 {
            return None;
        }
        let generics = generics_text(item);
        // [R93.3-1] The key comes first: the places with no print.
        let unique_before = print::unique_count();
        let key = self
            .keys
            .as_ref()
            .and_then(|keys| parts::timed(parts::Part::Key, || body_key(keys, item, &generics, test_crate)));
        if let (Some(keys), Some(key)) = (&self.keys, &key)
            && keys.is_known(key)
        {
            parts::count_pointer();
            return Some(Line::Pointer(key.clone()));
        }
        let mut found = record(name.to_string(), body, level, self.target, &generics, Some(item.def_id()));
        if level == Level::N0 {
            Self::add_n0_facts(&mut found, item, body);
        }
        // [R93.3-1] A record whose work called `unique` gets no key.
        let key = key.filter(|_| print::unique_count() == unique_before);
        Some(Line::Full(Box::new(found), key))
    }

    /// The facts of an N0 record: the reach and the forms.
    fn add_n0_facts(found: &mut BodyRecord, item: CrateItem, body: &Body) {
        parts::timed(parts::Part::Reach, || add_reach(found, item, body));
        parts::timed(parts::Part::Forms, || add_forms(found, item, body));
    }

    /// The N3 line of a body with its callees inlined. `None`: the body has no inlined call.
    fn inlined_line(&self, callees: &HashMap<String, Body>, item: CrateItem, body: &Body, name: &str) -> Option<Line> {
        let full = inline::inline_calls(body, callees)?;
        Some(Line::full(record(
            name.to_string(),
            &full,
            self.level,
            self.target,
            &generics_text(item),
            Some(item.def_id()),
        )))
    }
}

/// [R93.3-1] The key of the record of a body in the store of Semilla. `None`: the body has a
/// place with no print.
fn body_key(keys: &bodykey::Keys, item: CrateItem, generics: &str, test_crate: Option<&String>) -> Option<String> {
    rustc_middle::ty::tls::with(|tcx| {
        let def = rustc_public::rustc_internal::internal(tcx, item.def_id());
        let places = guarded(|| keys.places(tcx, def)).flatten()?;
        let flags = format!("{} {:?}", item.requires_monomorphization(), test_crate);
        let parts = [generics.to_string(), places, flags];
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        keys.key(tcx, def, &parts)
    })
}

/// The text of a `#[test]` descriptor names the crate `test` by the path `test::`.
fn with_test_crate(line: Line, test_crate: Option<&String>) -> Line {
    let Line::Full(mut found, key) = line else { return line };
    if let Some(path) = test_crate {
        let (from, to) = (format!("{path}::"), "test::");
        found.text = found.text.replace(&from, to);
        found.shape = found.shape.replace(&from, to);
    }
    Line::Full(found, key)
}
