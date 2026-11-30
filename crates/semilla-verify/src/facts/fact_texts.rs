//! The texts of the derived facts: the sides of an edit, the text of a signature part, the
//! text of a fact, and the groups of its sites.

use semilla_core::{Anchor, SiteGroup};
use semilla_syntax::Edit;

use super::{BODY_ADDED, BODY_REMOVED, Key, SOURCE_TEXT, assoc_label, assoc_path, parameter_description};

/// The display texts of the two sides of an edit: the source text (design 39.2), else the
/// compare text.
pub(super) struct Shown {
    pub(super) before: Option<String>,
    pub(super) after: Option<String>,
}

impl Shown {
    pub(super) fn of(edit: &Edit) -> Self {
        let shown = |source: &Option<String>, text: &Option<String>| source.clone().or_else(|| text.clone());
        Self {
            before: shown(&edit.source_before, &edit.text_before),
            after: shown(&edit.source_after, &edit.text_after),
        }
    }

    pub(super) fn old_new(&self) -> String {
        crate::edits::sides_text(self.before.as_deref().unwrap_or(""), self.after.as_deref().unwrap_or(""))
    }

    /// [R120.9-1] The words of a changed declaration of a `const` or a `static` whose head
    /// changes only in the attribute nodes of the item (`items`: the old and the new item):
    /// "attributes of the declaration", or "attributes and value" when the value changes too.
    /// `None` when the rest of the head (the name or the type) changes.
    pub(super) fn attribute_words(&self, items: [Option<&semilla_syntax::Item>; 2]) -> Option<&'static str> {
        let part = |text: &Option<String>, item: Option<&semilla_syntax::Item>| -> Option<(String, String, Vec<String>)> {
            let (head, value) = super::const_parts(text.as_deref())?;
            let attrs = item?.display.attrs.clone();
            let rest = attrs
                .iter()
                .fold(head.as_str(), |rest, attr| rest.strip_prefix(attr.as_str()).map_or(rest, str::trim_start));
            Some((rest.to_string(), value, attrs))
        };
        let (old, new) = (part(&self.before, items[0])?, part(&self.after, items[1])?);
        (old.0 == new.0 && old.2 != new.2).then_some(if old.1 == new.1 {
            "attributes of the declaration"
        } else {
            "attributes and value"
        })
    }
}

/// The key and the text of the fact of a signature edit of one node.
pub(super) fn signature_node_fact(edit: &Edit, anchor: &Anchor, part: &str, shown: &Shown) -> (Key, String) {
    let name = match part {
        "param" => "parameter",
        "params" => "parameter order",
        "ret" => "return type",
        "generics" => "generics",
        "where" => "where clause",
        "qualifiers" => "qualifiers",
        "text" => SOURCE_TEXT,
        "body" if edit.node_before.is_none() => BODY_ADDED,
        "body" => BODY_REMOVED,
        _ => part,
    };
    // The net (batch 6a, A6): a changed text that no other fact shows.
    let text = if part == "text" {
        match &edit.attr_after {
            // A part of an associated constant or type of an impl.
            Some(label) => {
                let side = |text: &Option<String>| text.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string);
                let visibility = label.starts_with("visibility");
                let change = match (side(&shown.before), side(&shown.after)) {
                    (None, Some(new)) if !visibility => format!("added `{}`", semilla_syntax::tree::one_line(&new)),
                    (Some(old), None) if !visibility => format!("removed `{}`", semilla_syntax::tree::one_line(&old)),
                    (old, new) => format!(
                        "`{}` → `{}`",
                        old.unwrap_or_else(|| "private".into()),
                        new.unwrap_or_else(|| "private".into())
                    ),
                };
                format!("{label} in `{}`: {change}", anchor.item)
            }
            None => format!("changed source text with no other fact, in `{}`: {}", anchor.item, shown.old_new()),
        }
    } else if part == "body" {
        // A body on one side only (design 37.1). The text has the full body
        // (design 54.7).
        let body = edit.text_after.as_deref().or(edit.text_before.as_deref()).unwrap_or("");
        let verb = if name == BODY_ADDED { "body added to" } else { "body removed from" };
        format!("{verb} `{}`: `{}`", anchor.item, semilla_syntax::tree::full(body))
    } else {
        parameter_description(anchor, name, edit)
    };
    // A part of an associated constant or type has the category of its
    // change (design 36.2): the key is the member and the part.
    match assoc_label(edit) {
        Some((part, member)) => ((assoc_path(&anchor.item, member), part.to_string()), text),
        None => ((anchor.to_string(), name.to_string()), text),
    }
}

/// The text of a fact: its descriptions, or its part, with the public API note.
pub(super) fn fact_text(key: &Key, descriptions: &[String], declaration_note: Option<&str>, warning_attribute: bool) -> String {
    let text = if descriptions.is_empty() {
        format!("{} of `{}`", key.1, key.0)
    } else {
        descriptions.join("; ")
    };
    // The note shows for each bound change, and for each other declaration change
    // that no changed body makes a fact to read.
    match declaration_note {
        Some(note) => format!("{text} ({note})"),
        _ if warning_attribute => format!("{text} (a different crate that uses the item can get a different warning)"),
        _ => text,
    }
}

/// The sites of a fact in groups of an equal label, the largest group first.
pub(super) fn site_groups(sites: Option<&Vec<(String, Anchor)>>) -> Vec<SiteGroup> {
    let mut groups: Vec<SiteGroup> = Vec::new();
    for (label, site) in sites.into_iter().flatten() {
        match groups.iter_mut().find(|g| g.edit == *label) {
            Some(group) => group.sites.push(site.clone()),
            None => groups.push(SiteGroup {
                edit: label.clone(),
                sites: vec![site.clone()],
            }),
        }
    }
    groups.sort_by_key(|a| std::cmp::Reverse(a.sites.len()));
    groups
}
