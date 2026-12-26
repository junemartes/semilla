//! The items of the library on the map.

use std::collections::HashMap;

use semilla_core::view::Status;

use super::packages::Packages;
use super::project::{MemberKind, NewMember, NodeKind, Project, Text};
use crate::facts::{Library, LibraryItem};

/// The member of each library item, by its file, the line of its name, and its name.
#[derive(Default)]
pub(super) struct LibraryMembers<'a> {
    pub(super) members: HashMap<(&'a str, u32, &'a str), usize>,
    /// The node of each type, by its file and its name.
    nodes: HashMap<(&'a str, &'a str), usize>,
}

/// One step of the way of the library to the map.
struct NewItem<'a, 'r> {
    library: &'a Library,
    packages: &'r Packages<'a>,
    item: &'a LibraryItem,
    kind: Option<MemberKind<'a>>,
}

impl LibraryItem {
    /// The kind of the card. A type has none: it has a node.
    fn card(&self) -> Option<MemberKind<'static>> {
        match self.kind.as_str() {
            "FN" => Some(MemberKind::Function),
            "CONST" => Some(MemberKind::Item("const")),
            "STATIC" => Some(MemberKind::Item("static")),
            "TYPE_ALIAS" => Some(MemberKind::Item("type")),
            "MACRO_RULES" | "MACRO_DEF" => Some(MemberKind::Item("macro_rules")),
            _ => None,
        }
    }

    /// The line of the name.
    fn line(&self) -> u32 {
        self.lines[1]
    }
}

impl<'a> LibraryMembers<'a> {
    /// Adds each item to the map. The types come first, so a method finds the node of its type.
    pub(super) fn add(library: &'a Library, project: &mut Project<'a>, packages: &Packages<'a>) -> Self {
        let mut items: Vec<_> = library.items.iter().map(|item| (item.card(), item)).collect();
        items.sort_by_key(|(kind, item)| (kind.is_some(), &item.path, item.line()));
        items.into_iter().fold(LibraryMembers::default(), |mut added, (kind, item)| {
            let new = NewItem {
                library,
                packages,
                item,
                kind,
            };
            let node = new.node(project, &mut added.nodes);
            let member = project.add_member(node, new.member(), packages);
            added.members.insert((&item.path, item.line(), &item.name), member);
            added
        })
    }
}

impl<'a> NewItem<'a, '_> {
    fn node(&self, project: &mut Project<'a>, nodes: &mut HashMap<(&'a str, &'a str), usize>) -> usize {
        let path = self.item.path.as_str();
        let mut add = |kind, name| project.add_node(path, NodeKind::Item(kind), name, self.packages);
        match (&self.kind, &self.item.owner) {
            (None, _) => {
                let node = add(&self.item.kind, &self.item.name);
                nodes.insert((path, &self.item.name), node);
                node
            }
            (Some(_), Some(owner)) => *nodes.entry((path, &owner.name)).or_insert_with(|| add(&owner.kind, &owner.name)),
            (Some(_), None) => project.file_node(path, self.packages),
        }
    }

    fn member(&self) -> NewMember<'a> {
        let item = self.item;
        let [first, _, last] = item.lines;
        let name = match self.kind {
            None => "definition".to_string(),
            Some(MemberKind::Function) => item.name.clone(),
            Some(kind) => format!("{kind} {}", item.name),
        };
        let text = if self.kind == Some(MemberKind::Function) {
            self.text()
        } else {
            Text::InFile
        };
        NewMember {
            path: &item.path,
            kind: self.kind.unwrap_or(MemberKind::Definition),
            name,
            lines: [first, last],
            line: item.line(),
            header: item.owner.as_ref().filter(|_| self.kind.is_some()).map_or("", |owner| &owner.header),
            status: Status::Same,
            text,
        }
    }

    /// The text of a function. A place outside the file gives no text.
    fn text(&self) -> Text<'a> {
        let file = self.library.files.get(&self.item.path);
        let [start, end] = self.item.bytes.map(|byte| byte as usize);
        file.and_then(|file| file.text.get(start..end)).map_or(Text::ChangedLines, Text::Known)
    }
}
