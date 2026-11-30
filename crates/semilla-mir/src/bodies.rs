//! The records of the local bodies of a crate at one level.

use std::collections::{HashMap, HashSet};

use rustc_public::mir::Body;
use rustc_public::{CrateDef, CrateItem};

use crate::{
    BodyRecord, INTENT_CRATE, Level, Line, NameRecord, add_forms, add_reach, body_names, bodykey, callee_texts, config, config_record, def_paths,
    failed_record, generics_text, guarded, harness, harness_record, inline, inline_candidates, item_body, names_key, normalize, parts, print, reach,
    record, test_crate_path, twins, variant_fields,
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
    let by_def: HashMap<rustc_public::DefId, &Body> = bodies.iter().map(|(item, body)| (item.def_id(), body)).collect();
    let literal = literal_lines(&bodies, level, target);
    let twins = guarded(|| rustc_middle::ty::tls::with(twins::Twins::of));
    let records = Records {
        level,
        target,
        keys,
        harness,
        callees,
        by_def,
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
    callees: Option<inline::Callees>,
    by_def: HashMap<rustc_public::DefId, &'a Body>,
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
        // [R93.3-1] The key comes first: the places with no print, and the names of the
        // expanded code (a part of the key and of the record).
        let unique_before = print::unique_count();
        let early = (level == Level::N0 && self.keys.is_some()).then(|| body_names(item));
        let key = match (&self.keys, &early) {
            (Some(keys), Some(names)) if print::unique_count() == unique_before => {
                parts::timed(parts::Part::Key, || body_key(keys, item, body, &generics, names.as_deref(), test_crate))
            }
            _ => None,
        };
        if let (Some(keys), Some(key)) = (&self.keys, &key)
            && keys.is_known(key)
        {
            parts::count_pointer();
            return Some(Line::Pointer(key.clone()));
        }
        let early_names = early;
        let mut found = record(name.to_string(), body, level, self.target, &[], &generics, Some(item.def_id()));
        if level == Level::N0 {
            self.add_n0_facts(&mut found, item, body, || early_names.unwrap_or_else(|| body_names(item)));
        }
        // [R93.3-1] A record whose work called `unique` gets no key.
        let key = key.filter(|_| print::unique_count() == unique_before);
        Some(Line::Full(Box::new(found), key))
    }

    /// The facts of an N0 record: the reach, the forms, the facts of the intent crate, the
    /// callees, the types, the uses, and the names. `names` gives the names of the expanded
    /// code, after the other facts.
    fn add_n0_facts(&self, found: &mut BodyRecord, item: CrateItem, body: &Body, names: impl FnOnce() -> Option<Vec<NameRecord>>) {
        parts::timed(parts::Part::Reach, || add_reach(found, item, body));
        parts::timed(parts::Part::Forms, || add_forms(found, item, body));
        // [R101.4-1] The callees of a closure of the intent crate (design 101).
        if found.name.starts_with(INTENT_CRATE) && found.name.contains("{closure#") {
            found.callee_texts = guarded(|| callee_texts(body)).unwrap_or_default();
        }
        // [R103.6-1] The definition paths of the items that a record of the
        // intent crate names (design 103).
        if found.name.starts_with(INTENT_CRATE) {
            found.def_paths = guarded(|| def_paths(body)).unwrap_or_default();
        }
        if found.name.starts_with(INTENT_CRATE) && found.name.contains("{closure#") {
            found.variant_fields = guarded(|| variant_fields(body)).unwrap_or_default();
        }
        let reach_started = std::time::Instant::now();
        found.live_callees = guarded(|| reach::live_callees(item.def_id(), body, &self.by_def)).flatten();
        if let Some((sure, ends)) = guarded(|| reach::sure_callees(item.def_id(), body, &self.by_def)).flatten() {
            found.sure_callees = Some(sure);
            found.sure_ends = Some(ends).filter(|ends| !ends.is_empty());
        }
        // No list: the driver failed. The marker makes the body opaque.
        found.adts = guarded(|| reach::adts(body)).unwrap_or_else(|| vec!["?".to_string()]);
        // A type alias of a crate outside the workspace: an entry `alias PATH`.
        let aliases = guarded(|| {
            rustc_middle::ty::tls::with(|tcx| {
                let local = rustc_public::rustc_internal::internal(tcx, item.def_id()).as_local();
                local.map(|local| config::aliases(tcx, local).iter().map(|path| format!("alias {path}")).collect::<Vec<_>>())
            })
        });
        found.adts.extend(aliases.flatten().unwrap_or_else(|| vec!["?".to_string()]));
        // The items and the types by the resolution of the compiler.
        let uses = guarded(|| {
            rustc_middle::ty::tls::with(|tcx| {
                let local = rustc_public::rustc_internal::internal(tcx, item.def_id()).as_local();
                local.map(|local| config::uses(tcx, local))
            })
        });
        for entry in uses.flatten().unwrap_or_else(|| vec!["?".to_string()]) {
            if !found.adts.contains(&entry) {
                found.adts.push(entry);
            }
        }
        parts::add(parts::Part::Reach, reach_started);
        // The names of the expanded code. No list: the marker `?` in `adts` makes the body
        // opaque.
        let names = names();
        match names {
            Some(names) => {
                found.names = names;
            }
            None => {
                if !found.adts.iter().any(|entry| entry == "?") {
                    found.adts.push("?".to_string());
                }
            }
        }
    }

    /// The N3 line of a body with its callees inlined. `None`: the body has no inlined call.
    fn inlined_line(&self, callees: &inline::Callees, item: CrateItem, body: &Body, name: &str) -> Option<Line> {
        let mut inlined = Vec::new();
        let full = inline::inline_calls_named(body, callees, inline::Scope::All, &mut inlined)?;
        // The N3 term comes from a body with only the loop-free callees inlined: a body
        // with all callees inlined often has a loop (from one callee) and then no term.
        // If that body has too many paths for a term, the next tries inline only the
        // small, then the tiny loop-free callees. The text and the term are two separate normal forms
        // of the same behavior.
        let mut tries = Vec::new();
        if normalize::is_loop_free(&full) {
            tries.push(full.clone());
        }
        for scope in [inline::Scope::LoopFree, inline::Scope::SmallLoopFree, inline::Scope::TinyLoopFree] {
            tries.push(inline::inline_calls(body, callees, scope).unwrap_or_else(|| body.clone()));
        }
        let mut found = record(
            name.to_string(),
            &full,
            self.level,
            self.target,
            &tries,
            &generics_text(item),
            Some(item.def_id()),
        );
        inlined.sort();
        found.inlined = inlined;
        Some(Line::full(found))
    }
}

/// [R93.3-1] The key of the record of a body in the store of Semilla. `None`: the body has a
/// place with no print.
fn body_key(
    keys: &bodykey::Keys,
    item: CrateItem,
    body: &Body,
    generics: &str,
    names: Option<&[NameRecord]>,
    test_crate: Option<&String>,
) -> Option<String> {
    rustc_middle::ty::tls::with(|tcx| {
        let def = rustc_public::rustc_internal::internal(tcx, item.def_id());
        let places = guarded(|| keys.places(tcx, def)).flatten()?;
        let flags = format!("{} {:?}", item.requires_monomorphization(), test_crate);
        // [R99.8-1] The lines of the names are relative to their items, in the
        // file of the span of the record (design 99.8).
        let file = guarded(|| body.span.get_filename()).unwrap_or_default();
        let parts = [
            generics.to_string(),
            places,
            names.map_or_else(|| "null".to_string(), |names| names_key(keys, &file, names)),
            flags,
        ];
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
        found.term = found.term.map(|term| term.replace(&from, to));
    }
    Line::Full(found, key)
}
