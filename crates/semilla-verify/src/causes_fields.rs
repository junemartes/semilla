//! [R120.8-1] A change of a field as a possible cause of an indirect difference.
//!
//! A change of a field is a change of its type for the symbol links (rule 3 of design 44). The
//! compiled code of a body depends on a field only by these facts of the compiler:
//!
//! - a MIR place of the body has the field, or the body builds or matches the type by its fields
//!   (an aggregate, a pattern);
//! - an added or a removed field changes the index of the other fields of its type, so a place
//!   with a different field of the type counts too;
//! - an element of the body holds a value of the type (a move, a copy, a drop, the value of a
//!   call): the layout of the type comes from its fields.
//!
//! So an entry whose edits change only fields is a cause of a body through the type only by one
//! of these facts. A body whose record has no list of held types keeps the entry as a possible
//! cause. A symbol of a different definition that names the type (a chain of definitions, rule 4
//! of design 44) is not a link through the type: the entry stays a cause.

use std::collections::BTreeSet;

use semilla_syntax::{Edit, EditKind, ItemKind, Workspace};

/// The fields that one entry changes. `only` is false for an entry with an edit that is not at
/// a field: the rule does not apply to it.
#[derive(Clone, Debug, Default)]
pub(super) struct FieldChange {
    /// True if each edit of the entry that can change a definition is at a field.
    only: bool,
    /// The changed fields, on the two sides.
    fields: BTreeSet<String>,
    /// The types of the changed fields: the struct, or the variant and its enum.
    types: BTreeSet<String>,
    /// The types of an added or a removed field: the index of each other field of the type
    /// changes.
    shift: BTreeSet<String>,
}

/// The fields and the held types that the changed MIR elements of one body name.
#[derive(Debug, Default)]
pub(super) struct BodyFields {
    /// True if the record of the body has no symbol data or no list of the held types.
    no_data: bool,
    /// The fields of the places, the aggregates, and the patterns of the changed elements.
    fields: BTreeSet<String>,
    /// The types of `fields`.
    types: BTreeSet<String>,
    /// The structs, the enums, and the unions whose values the changed elements hold.
    held: BTreeSet<String>,
}

/// True if `item` is a field of the side.
fn is_field(ws: &Workspace, item: &str) -> bool {
    ws.items.get(item).is_some_and(|found| found.kind == ItemKind::Field)
}

impl FieldChange {
    /// The fields of the edits of one entry that can change a definition. `pair`: the entry is
    /// a pair of the step (a rename, a move), which changes no parent.
    pub(super) fn of<'e>(edits: impl Iterator<Item = &'e Edit>, sides: [&Workspace; 2], pair: bool) -> FieldChange {
        let mut out = FieldChange {
            only: !pair,
            ..FieldChange::default()
        };
        for edit in edits {
            out.add(edit, sides);
        }
        out.only &= !out.fields.is_empty();
        out
    }

    /// Adds the fields of one edit. An edit with no field at its anchors ends the rule.
    fn add(&mut self, edit: &Edit, sides: [&Workspace; 2]) {
        let fields: Vec<(usize, &String)> = [&edit.before, &edit.after]
            .into_iter()
            .enumerate()
            .filter_map(|(side, anchor)| Some((side, &anchor.as_ref()?.item)))
            .filter(|(side, item)| is_field(sides[*side], item))
            .collect();
        self.only &= !fields.is_empty();
        let shift = matches!(edit.kind, EditKind::ItemAdded | EditKind::ItemRemoved);
        let types: Vec<String> = fields.iter().flat_map(|(side, item)| crate::links::parents(sides[*side], item)).collect();
        if shift {
            self.shift.extend(types.iter().cloned());
        }
        self.types.extend(types);
        self.fields.extend(fields.into_iter().map(|(_, item)| item.clone()));
    }

    /// True if a symbol of a link is a changed field or its type, for an entry of the rule.
    pub(super) fn own(&self, symbol: &str) -> bool {
        self.only && (self.fields.contains(symbol) || self.types.contains(symbol))
    }

    /// [R120.8-1] True if the changes of the fields can change the compiled code of the body: the
    /// rule does not apply, the body has no data, a changed element names a changed field (or
    /// any field of a type whose field indices change), or it holds a value of a changed type.
    pub(super) fn reach(&self, body: &BodyFields) -> bool {
        !self.only
            || body.no_data
            || !self.fields.is_disjoint(&body.fields)
            || !self.shift.is_disjoint(&body.types)
            || !self.types.is_disjoint(&body.held)
    }
}

impl BodyFields {
    /// The fields and the held types of the changed elements of a body.
    pub(super) fn of(diff: Option<&crate::MirDiff>, places: &crate::links::Places, sides: [&Workspace; 2]) -> BodyFields {
        let with_data = |diff: &&crate::MirDiff| !diff.no_symbols && diff.old.iter().chain(&diff.new).all(|element| element.holds.is_some());
        let Some(diff) = diff.filter(with_data) else {
            return BodyFields {
                no_data: true,
                ..BodyFields::default()
            };
        };
        let elements = || (diff.old.iter().map(|element| (0, element))).chain(diff.new.iter().map(|element| (1, element)));
        let fields: BTreeSet<String> = elements()
            .flat_map(|(side, element)| element.symbols.iter().map(move |symbol| (side, symbol)))
            .filter_map(|(side, symbol)| places.item_of(side, symbol).filter(|item| is_field(sides[side], item)))
            .collect();
        let types = fields
            .iter()
            .flat_map(|item| sides.iter().flat_map(move |ws| crate::links::parents(ws, item)))
            .collect();
        let held = elements()
            .flat_map(|(side, element)| element.holds.iter().flatten().map(move |symbol| (side, symbol)))
            .filter_map(|(side, symbol)| places.item_of(side, symbol))
            .collect();
        BodyFields {
            no_data: false,
            fields,
            types,
            held,
        }
    }
}
