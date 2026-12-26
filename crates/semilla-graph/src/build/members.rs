//! The member at a line of the new tree, or with a name in a file.

use std::collections::HashMap;

use super::project::{MemberKind, Project};

/// The members with a name, by their file.
pub(super) struct MemberLines<'a> {
    /// The member with its name on a line.
    names: HashMap<(&'a str, u32), usize>,
    /// The lines of each member.
    spans: HashMap<&'a str, Vec<Span>>,
    /// The members that are not a function, by their name. The lines start at the name.
    named: HashMap<&'a str, HashMap<String, Vec<Span>>>,
}

/// The first line and the last line of a member. The greatest span with a line is the span of
/// the innermost member.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Span {
    first: u32,
    last: u32,
    member: usize,
}

impl Span {
    fn innermost(spans: &[Span], line: u32) -> Option<usize> {
        spans
            .iter()
            .filter(|span| span.first <= line && line <= span.last)
            .max()
            .map(|span| span.member)
    }
}

impl<'a> MemberLines<'a> {
    pub(super) fn of(project: &Project<'a>) -> Self {
        let mut lines = MemberLines {
            names: HashMap::new(),
            spans: HashMap::new(),
            named: HashMap::new(),
        };
        (0..project.members.len())
            .filter(|&member| project.members[member].line > 0)
            .for_each(|member| lines.add(project, member));
        lines
    }

    fn add(&mut self, project: &Project<'a>, number: usize) {
        let (path, member) = (project.path(number), &project.members[number]);
        let [first, last] = member.lines;
        let span = |first| Span { first, last, member: number };
        self.names.insert((path, member.line), number);
        self.spans.entry(path).or_default().push(span(first));
        let name = match member.kind {
            MemberKind::Function => return,
            MemberKind::Definition => project.nodes[member.node].name,
            _ => member.name.rsplit(' ').next().unwrap_or_default(),
        };
        let named = self.named.entry(path).or_default();
        named.entry(name.to_string()).or_default().push(span(member.line));
    }

    /// The member with its name on this line.
    pub(super) fn with_name_at(&self, path: &str, line: u32) -> Option<usize> {
        self.names.get(&(path, line)).copied()
    }

    /// The innermost member with this line.
    pub(super) fn around(&self, path: &str, line: u32) -> Option<usize> {
        Span::innermost(self.spans.get(path)?, line)
    }

    /// The type or the other item with this name around a line. The index can give the first
    /// line of an item with attributes, or the line of its name.
    pub(super) fn named(&self, path: &str, name: &str, line: u32) -> Option<usize> {
        Span::innermost(self.named.get(path)?.get(name)?, line)
    }
}
