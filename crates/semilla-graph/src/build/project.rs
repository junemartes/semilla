//! The map of the project: the files, the nodes, and the members.
//!
//! A node is a type, a trait, an `impl` block of a type with no node, or the free items of a
//! file. A member is one card. The numbers of the nodes and of the members come from the
//! order in which this module adds them. First come the items of the project in the order of
//! their files and lines, then the cards for the other changed lines, then the library. So a
//! link to an item of the project does not depend on the facts.

use std::collections::HashMap;
use std::fmt::{self, Display, Formatter};

use semilla_core::view::Status;
use semilla_tools::paths::TreePath;

use super::block::Language;
use super::packages::{Packages, SourcePath};
use super::places::{Home, Spot};

#[derive(Default)]
pub(super) struct Project<'a> {
    pub(super) files: Vec<File<'a>>,
    pub(super) nodes: Vec<Node<'a>>,
    pub(super) members: Vec<Member<'a>>,
    numbers: HashMap<&'a str, usize>,
    /// The node with the free items of a file.
    pub(super) free: HashMap<usize, usize>,
    /// The member for the lines of one file at a node that no other member has. An `impl` block
    /// can be in a different file than its type.
    others: HashMap<(usize, &'a str), usize>,
}

pub(super) struct File<'a> {
    pub(super) path: &'a str,
    pub(super) region: String,
    pub(super) nodes: Vec<usize>,
}

pub(super) struct Node<'a> {
    pub(super) file: usize,
    pub(super) kind: NodeKind<'a>,
    pub(super) name: &'a str,
    pub(super) members: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NodeKind<'a> {
    /// The word of the syntax: `struct`, `trait`, `impl`, … The page has it in small letters.
    Item(&'a str),
    /// The free items of a Rust file.
    Module,
    /// A file of a different language.
    File,
}

/// One card.
pub(super) struct Member<'a> {
    pub(super) node: usize,
    pub(super) kind: MemberKind<'a>,
    pub(super) name: String,
    pub(super) file: usize,
    /// The first line and the last line.
    pub(super) lines: [u32; 2],
    /// The line of the name. It is 0 for the lines that no item has.
    pub(super) line: u32,
    /// The text of the `impl` block before its body.
    pub(super) header: &'a str,
    pub(super) status: Status,
    pub(super) text: Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MemberKind<'a> {
    /// The definition of a type.
    Definition,
    Function,
    /// The word of the syntax: `const`, `macro_rules`, …
    Item(&'a str),
    /// The changed lines that no item has.
    Other,
}

/// The source of the text of a card with no change. A card has whole lines of the new tree, also
/// when two items are on one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Text {
    /// The lines of the item.
    Lines,
    /// The lines of the item with the comments above it.
    WithComments,
    /// The card shows only changed lines.
    ChangedLines,
}

/// A new member, with no number.
pub(super) struct NewMember<'a> {
    pub(super) path: &'a str,
    pub(super) kind: MemberKind<'a>,
    pub(super) name: String,
    pub(super) lines: [u32; 2],
    pub(super) line: u32,
    pub(super) header: &'a str,
    pub(super) status: Status,
    pub(super) text: Text,
}

impl Display for NodeKind<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            NodeKind::Item(word) => f.write_str(&word.to_lowercase()),
            NodeKind::Module => f.write_str("mod"),
            NodeKind::File => f.write_str("file"),
        }
    }
}

impl Display for MemberKind<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MemberKind::Definition => "def",
            MemberKind::Function => "fn",
            MemberKind::Item(word) => word,
            MemberKind::Other => "other",
        })
    }
}

impl<'a> Member<'a> {
    /// The trait of the `impl` block of the member: `Display` of `impl<T> Display for Name<T>`.
    /// It is empty for a method of the type itself.
    pub(super) fn implemented_trait(&self) -> &'a str {
        let header = self.header.trim_start_matches(|ch: char| ch.is_whitespace());
        let header = header.split_once("impl").map_or(header, |(_, header)| header.trim_start());
        let header = if header.starts_with('<') {
            Self::after_parameters(header)
        } else {
            header
        };
        // The word `for` in `for<'a> Fn(&'a T)` is a part of a type.
        let has_trait = header
            .match_indices(" for ")
            .any(|(at, sign)| !header[at + sign.len()..].trim_start().starts_with('<'));
        if has_trait {
            header.split(" for ").next().unwrap_or_default().trim()
        } else {
            ""
        }
    }

    /// The text after the type parameters at the start of a text.
    fn after_parameters(text: &str) -> &str {
        let mut depth = 0_usize;
        let mut before = ' ';
        let end = text.char_indices().find(|&(_, ch)| {
            match ch {
                '<' => depth += 1,
                // The `>` of `->` closes nothing.
                '>' if before != '-' => depth = depth.saturating_sub(1),
                _ => {}
            }
            before = ch;
            depth == 0
        });
        end.map_or("", |(at, _)| &text[at + 1..])
    }
}

impl<'a> NewMember<'a> {
    /// The lines of a file that no item has.
    fn other(path: &'a str, name: &str) -> Self {
        NewMember {
            path,
            kind: MemberKind::Other,
            name: name.to_string(),
            lines: [0, 0],
            line: 0,
            header: "",
            status: Status::Same,
            text: Text::ChangedLines,
        }
    }
}

impl<'a> Project<'a> {
    pub(super) fn path(&self, member: usize) -> &'a str {
        self.files[self.members[member].file].path
    }

    pub(super) fn in_library(&self, member: usize) -> bool {
        self.path(member).in_library()
    }

    fn file(&mut self, path: &'a str, packages: &Packages<'a>) -> usize {
        *self.numbers.entry(path).or_insert_with(|| {
            self.files.push(File {
                path,
                region: packages.region(path).name.to_string(),
                nodes: Vec::new(),
            });
            self.files.len() - 1
        })
    }

    pub(super) fn add_node(&mut self, path: &'a str, kind: NodeKind<'a>, name: &'a str, packages: &Packages<'a>) -> usize {
        let file = self.file(path, packages);
        let node = self.nodes.len();
        self.files[file].nodes.push(node);
        self.nodes.push(Node {
            file,
            kind,
            name,
            members: Vec::new(),
        });
        node
    }

    pub(super) fn add_member(&mut self, node: usize, new: NewMember<'a>, packages: &Packages<'a>) -> usize {
        let file = self.file(new.path, packages);
        let member = self.members.len();
        self.nodes[node].members.push(member);
        self.members.push(Member {
            node,
            kind: new.kind,
            name: new.name,
            file,
            lines: new.lines,
            line: new.line,
            header: new.header,
            status: new.status,
            text: new.text,
        });
        member
    }

    /// The node for the free items of a Rust file, or for all of a different file.
    pub(super) fn file_node(&mut self, path: &'a str, packages: &Packages<'a>) -> usize {
        let file = self.file(path, packages);
        if let Some(&node) = self.free.get(&file) {
            return node;
        }
        let kind = match Language::of(path) {
            Language::Rust => NodeKind::Module,
            Language::Other => NodeKind::File,
        };
        let node = self.add_node(path, kind, path.file_name(), packages);
        self.free.insert(file, node);
        node
    }

    /// The member at a place. The first line of a place with no member adds the member.
    pub(super) fn member_at(&mut self, spot: Spot<'a>, packages: &Packages<'a>) -> usize {
        let (node, name) = match spot.home {
            Home::Member(member) => return member,
            Home::Node(node) => (node, "impl lines"),
            Home::File => (
                self.file_node(spot.file, packages),
                match Language::of(spot.file) {
                    Language::Rust => "file lines",
                    Language::Other => "changes",
                },
            ),
        };
        if let Some(&member) = self.others.get(&(node, spot.file)) {
            return member;
        }
        let member = self.add_member(node, NewMember::other(spot.file, name), packages);
        self.others.insert((node, spot.file), member);
        member
    }

    /// The member at a place, if the place has one.
    pub(super) fn known_member(&self, spot: Spot<'a>) -> Option<usize> {
        let node = match spot.home {
            Home::Member(member) => return Some(member),
            Home::Node(node) => node,
            Home::File => *self.free.get(self.numbers.get(spot.file)?)?,
        };
        self.others.get(&(node, spot.file)).copied()
    }
}
