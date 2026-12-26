//! The map of the project from the items of the checked diff and from the library.

use std::collections::{BTreeMap, HashMap, HashSet};

use semilla_core::view::Status;

use super::packages::{Module, Packages};
use super::places::{ItemHomes, Places};
use super::project::{MemberKind, NewMember, NodeKind, Project, Text};
use super::review::{Item, ItemKey, Kind, Review};

/// The map while the items of the checked diff go to it.
pub(super) struct Structure<'a, 'r> {
    packages: &'r Packages<'a>,
    items: HashMap<ItemKey<'a>, &'r Item<'a>>,
    files: HashSet<&'a str>,
    /// The full path of each imported name of a file.
    imports: HashMap<(&'a str, &'a str), &'a str>,
    /// The node of each type, by its file and its name.
    types: HashMap<(&'a str, &'a str), usize>,
    /// The nodes of the types of a package, by the folder of the package and the name.
    crate_types: HashMap<(&'r str, &'a str), Vec<usize>>,
    homes: ItemHomes<'a>,
    project: Project<'a>,
}

impl<'a> Project<'a> {
    /// The items of the project, and then a member for each line of code that no item has.
    pub(super) fn of(review: &Review<'a>, packages: &Packages<'a>) -> (Self, Places<'a>) {
        let mut structure = Structure::new(review, packages);
        let mut files: BTreeMap<&str, Vec<&Item<'a>>> = BTreeMap::new();
        for item in &review.items {
            files.entry(item.key().0).or_default().push(item);
        }
        let impls: Vec<&Item<'a>> = files.values().flatten().copied().filter(|item| item.site.kind == Kind::Impl).collect();
        for items in files.values_mut() {
            items.sort_by_key(|item| item.site.line);
        }
        let items: Vec<&Item<'a>> = files.into_values().flatten().collect();
        for item in items.iter().filter(|item| item.site.kind == Kind::Type) {
            structure.add_type(item);
        }
        for item in impls {
            structure.add_impl(item);
        }
        for item in items {
            structure.add_member(item);
        }
        let Structure { mut project, homes, .. } = structure;
        let places = Places::of(review, homes);
        for code in review.code() {
            project.member_at(places.of_code(code), code.file, packages);
        }
        (project, places)
    }
}

impl<'a, 'r> Structure<'a, 'r> {
    /// The most imports from the name of a type to its definition.
    const IMPORTS: usize = 7;

    fn new(review: &'r Review<'a>, packages: &'r Packages<'a>) -> Self {
        let imports = review.items.iter().flat_map(|item| {
            let names = item.site.item.imports.iter();
            names.map(|(name, full)| ((item.key().0, name.as_str()), full.as_str()))
        });
        Structure {
            packages,
            items: review.items.iter().map(|item| (item.key(), item)).collect(),
            files: review.items.iter().map(|item| item.key().0).collect(),
            imports: imports.collect(),
            types: HashMap::new(),
            crate_types: HashMap::new(),
            homes: ItemHomes::default(),
            project: Project::default(),
        }
    }

    fn add_type(&mut self, item: &Item<'a>) {
        let (path, name) = (item.key().0, item.site.name());
        let node = self.project.add_node(path, NodeKind::Item(&item.site.item.kind), name, self.packages);
        let member = NewMember {
            kind: MemberKind::Definition,
            name: "definition".to_string(),
            text: Text::in_file(item.status),
            ..NewMember::of(item)
        };
        let member = self.project.add_member(node, member, self.packages);
        self.homes.nodes.insert(item.key(), node);
        self.homes.members.insert(item.key(), member);
        self.types.insert((path, name), node);
        self.crate_types.entry((self.packages.region(path).folder, name)).or_default().push(node);
    }

    /// An `impl` block goes to the node of its type. Without this node it has its own node.
    fn add_impl(&mut self, item: &Item<'a>) {
        let path = item.key().0;
        let target = item.site.item.target.as_deref().unwrap_or_default();
        let found = self.type_of(path, target).or_else(|| self.only_type(path, target));
        let node = found.unwrap_or_else(|| {
            let kind = NodeKind::Item(&item.site.item.kind);
            self.project.add_node(path, kind, &item.site.item.name, self.packages)
        });
        self.homes.nodes.insert(item.key(), node);
    }

    /// The type with this name, if its package has only one.
    fn only_type(&self, path: &'a str, name: &'a str) -> Option<usize> {
        match self.crate_types.get(&(self.packages.region(path).folder, name))?[..] {
            [node] => Some(node),
            _ => None,
        }
    }

    /// The node of a type. The imports lead from a file to the file that defines the type.
    fn type_of(&self, path: &'a str, name: &'a str) -> Option<usize> {
        let names = std::iter::successors(Some((path, name)), |&(path, name)| self.imported(path, name));
        names.take(Self::IMPORTS + 1).find_map(|name| self.types.get(&name).copied())
    }

    /// The file of an imported name, and the name in this file.
    fn imported(&self, path: &'a str, name: &'a str) -> Option<(&'a str, &'a str)> {
        let full = self.imports.get(&(path, name))?;
        let (from, name) = full.rsplit_once("::")?;
        let module = self.module(&self.packages.module(path)?, from)?;
        let file = module.files().iter().find_map(|file| self.files.get(file.as_str()).copied())?;
        Some((file, name))
    }

    /// The module of a path in a `use` item of the module `here`.
    fn module(&self, here: &Module<'a>, from: &'a str) -> Option<Module<'a>> {
        let mut from: Vec<&str> = from.split("::").collect();
        let first = from.remove(0);
        let up = from.iter().take_while(|part| **part == "super").count();
        let (package, base) = match first {
            "crate" => (here.package, &[][..]),
            "self" => (here.package, &here.path[..]),
            "super" => (here.package, &here.path[..here.path.len().saturating_sub(1 + up)]),
            name => (self.packages.of_crate(name)?, &[][..]),
        };
        let from = if first == "super" { &from[up..] } else { &from[..] };
        Some(Module {
            package,
            path: base.iter().chain(from).copied().collect(),
        })
    }

    fn parent(&self, item: &Item<'a>) -> Option<&'r Item<'a>> {
        self.items.get(&(item.key().0, item.site.item.parent?)).copied()
    }

    /// Adds the card of an item that is not a type. An item in a type or in an `impl` block goes
    /// to its node, and a different item goes to the node of its file.
    fn add_member(&mut self, item: &Item<'a>) {
        let kind = match item.site.kind {
            Kind::Type | Kind::Impl | Kind::Inner | Kind::Import | Kind::Module => return,
            Kind::Function => MemberKind::Function,
            Kind::Text | Kind::Other => MemberKind::Item(&item.site.item.kind),
        };
        let around: Vec<&Item<'a>> = std::iter::successors(self.parent(item), |item| self.parent(item)).collect();
        let owner = around.iter().position(|item| item.site.kind.has_node());
        let modules = around[..owner.unwrap_or(around.len())]
            .iter()
            .filter(|item| item.site.kind == Kind::Module);
        let modules: String = modules.rev().flat_map(|module| [module.site.name(), " > "]).collect();
        let owner = owner.map(|at| around[at]);
        let node = owner.and_then(|owner| self.homes.nodes.get(&owner.key()).copied());
        let node = node.unwrap_or_else(|| self.project.file_node(item.key().0, self.packages));
        let name = if kind == MemberKind::Function {
            item.site.name()
        } else {
            &item.site.item.name
        };
        let member = NewMember {
            kind,
            name: modules + name,
            header: owner
                .filter(|owner| owner.site.kind == Kind::Impl)
                .map_or("", |owner| &owner.site.item.name),
            text: match &item.site.item.function {
                Some(function) => Text::Known(&function.text),
                None if item.site.kind == Kind::Text => Text::in_file(item.status),
                None => Text::ChangedLines,
            },
            ..NewMember::of(item)
        };
        let member = self.project.add_member(node, member, self.packages);
        self.homes.members.insert(item.key(), member);
    }
}

impl Text<'_> {
    /// A removed item has no text in the new tree.
    fn in_file(status: Status) -> Self {
        if status == Status::Removed { Text::ChangedLines } else { Text::InFile }
    }
}

impl<'a> NewMember<'a> {
    fn of(item: &Item<'a>) -> Self {
        NewMember {
            path: item.key().0,
            kind: MemberKind::Other,
            name: String::new(),
            lines: [item.site.first, item.site.last],
            line: item.site.line,
            header: "",
            status: item.status,
            text: Text::ChangedLines,
        }
    }
}
