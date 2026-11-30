//! [R112.1-3] The items that an attribute macro makes next to an item with the same path.
//!
//! An attribute macro can give back its item and add an item with the same name in the same
//! module: `#[test] fn t` gives the function `k::tests::t` and its test descriptor, a `static`
//! with the def path `k::tests::t` too. Two items with one path and different kinds are two
//! items. The record of the made item, and the record of each body inside it (the closure of
//! the descriptor), get the segment `{#[MACRO]}` after the path: `k::tests::t::{#[test]}` and
//! `k::tests::t::{#[test]}::{closure#0}`. So no map by path takes the made item for the body of
//! the function, and no closure of the made item has the name of a closure of the function.
//!
//! The compiler gives the origin, with no name list: the span of the made item comes from the
//! expansion of an attribute macro, and the span of the other item does not.

use std::collections::HashMap;

use rustc_hir::def::DefKind;
use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::{DefId, LocalDefId};
use rustc_span::hygiene::{ExpnKind, MacroKind};

/// The made items of a crate, each one with the name of the attribute macro that makes it.
pub(crate) struct Twins(HashMap<LocalDefId, String>);

/// The new names of the record of one body of a made item: each text `{path}::{closure#`
/// becomes `{path}::{#[MACRO]}::{closure#`, and the record of the made item itself gets the
/// name `{path}::{#[MACRO]}`.
pub(crate) struct Rename {
    path: String,
    marked: String,
}

/// One named item of the crate: its module, its name, its kind, and the attribute macro whose
/// expansion makes its span (`None`: the span is not from an attribute macro).
struct Named {
    def: LocalDefId,
    key: (DefId, rustc_span::Symbol),
    kind: DefKind,
    made_by: Option<rustc_span::Symbol>,
    expanded: bool,
}

impl Twins {
    /// The made items of the local crate.
    pub(crate) fn of(tcx: TyCtxt<'_>) -> Twins {
        let named: Vec<Named> = tcx
            .hir_crate_items(())
            .definitions()
            .filter_map(|def| {
                let key = (tcx.opt_parent(def.to_def_id())?, tcx.opt_item_name(def.to_def_id())?);
                let span = tcx.def_span(def);
                let made_by = match span.ctxt().outer_expn_data().kind {
                    ExpnKind::Macro(MacroKind::Attr, name) => Some(name),
                    _ => None,
                };
                Some(Named {
                    def,
                    key,
                    kind: tcx.def_kind(def),
                    made_by,
                    expanded: span.from_expansion(),
                })
            })
            .collect();
        let groups = named.iter().fold(HashMap::<_, Vec<&Named>>::new(), |mut groups, item| {
            groups.entry(item.key).or_default().push(item);
            groups
        });
        Twins(groups.values().flat_map(|group| Self::made_in(group)).collect())
    }

    /// The made items of one group of items with one module and one name: an item from an
    /// attribute macro whose kind differs from the kind of an item of the source in the group.
    fn made_in(group: &[&Named]) -> Vec<(LocalDefId, String)> {
        group
            .iter()
            .filter_map(|item| {
                let name = item.made_by?;
                group
                    .iter()
                    .any(|other| !other.expanded && other.kind != item.kind)
                    .then(|| (item.def, name.to_string()))
            })
            .collect()
    }

    /// The new names of the record of a body, if the body is a made item or a body inside one.
    /// `path` is the record name of the made item (the record name of its def path).
    pub(crate) fn rename(&self, tcx: TyCtxt<'_>, def: DefId, path: impl FnOnce(DefId) -> String) -> Option<Rename> {
        let root = tcx.typeck_root_def_id(def);
        let name = self.0.get(&root.as_local()?)?;
        let path = path(root);
        let marked = format!("{path}::{{#[{name}]}}");
        Some(Rename { path, marked })
    }
}

impl Rename {
    /// The JSON text of a record with the new names. The text keeps the order of the members.
    pub(crate) fn json(&self, record: &impl serde::Serialize) -> String {
        let text = serde_json::to_string(record).expect("a record is valid JSON");
        let own = format!("{{\"name\":{}", serde_json::Value::String(self.path.clone()));
        let text = match text.strip_prefix(&own) {
            Some(rest) => format!("{{\"name\":{}{rest}", serde_json::Value::String(self.marked.clone())),
            None => text,
        };
        self.closures(&text)
    }

    /// Replaces each text `{path}::{closure#` that is not the end of a longer path.
    fn closures(&self, text: &str) -> String {
        let from = format!("{}::{{closure#", self.path);
        let to = format!("{}::{{closure#", self.marked);
        let mut pieces = text.split(from.as_str());
        let first = pieces.next().unwrap_or_default().to_string();
        pieces.fold(first, |mut out, piece| {
            let joined = out.chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':');
            out.push_str(if joined { &from } else { &to });
            out.push_str(piece);
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Rename;

    /// A record with the name first, as the records of the driver.
    #[derive(serde::Serialize)]
    struct Record<'a> {
        name: &'a str,
        callees: Vec<&'a str>,
    }

    #[test]
    fn the_record_of_a_made_item_and_of_its_closure_get_the_mark_of_the_macro() {
        let rename = Rename {
            path: "k::tests::t".to_string(),
            marked: "k::tests::t::{#[test]}".to_string(),
        };
        let descriptor = Record {
            name: "k::tests::t",
            callees: vec!["k::tests::t::{closure#0}"],
        };
        assert_eq!(
            rename.json(&descriptor),
            r#"{"name":"k::tests::t::{#[test]}","callees":["k::tests::t::{#[test]}::{closure#0}"]}"#
        );
        // The closure calls the test function: the name of the function stays.
        let closure = Record {
            name: "k::tests::t::{closure#0}",
            callees: vec!["k::tests::t", "k::tests::t::{closure#0}"],
        };
        assert_eq!(
            rename.json(&closure),
            r#"{"name":"k::tests::t::{#[test]}::{closure#0}","callees":["k::tests::t","k::tests::t::{#[test]}::{closure#0}"]}"#
        );
        // A record of another path keeps its names, also a longer path with the same end.
        let other = Record {
            name: "k::tests::tt::{closure#0}",
            callees: vec!["ak::tests::t::{closure#0}", "j::k::tests::t::{closure#1}"],
        };
        assert_eq!(rename.json(&other), serde_json::to_string(&other).unwrap());
    }
}
