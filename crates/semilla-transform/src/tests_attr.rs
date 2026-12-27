//! The table test of the place of an added attribute: each kind of node that can have an
//! attribute, each set of docs and attributes above it, each place of the new attribute in
//! that set, and each form of the `add`. Each cell must be accepted with no coarse statement.
//! A plain comment above the first doc or attribute belongs to the whole node: a `comment`
//! statement on it and a `remove` of the attribute below it are both true.

use crate::coarse::Checker;
use crate::files::Files;

/// A kind of node: its old file with `@` for the docs and attributes above the node, the
/// scope that holds the node, the head text that a rewrite changes, and the new head text.
struct Kind {
    name: &'static str,
    file: &'static str,
    scope: &'static str,
    head: &'static str,
    new_head: &'static str,
}

const KINDS: [Kind; 12] = [
    Kind {
        name: "fn",
        file: "@pub fn f() {}\n\n/// Other.\npub fn other() {}\n",
        scope: "fn f",
        head: "pub fn f",
        new_head: "pub(crate) fn f",
    },
    Kind {
        name: "method",
        file: "pub struct S;\n\nimpl S {\n    @pub fn m() {}\n\n    /// Other.\n    pub fn n() {}\n}\n",
        scope: "fn m",
        head: "pub fn m",
        new_head: "pub(crate) fn m",
    },
    Kind {
        name: "struct",
        file: "@pub struct S {\n    pub a: u8,\n}\n\n/// Other.\npub struct T;\n",
        scope: "struct S",
        head: "pub struct S",
        new_head: "pub(crate) struct S",
    },
    Kind {
        name: "enum",
        file: "@pub enum E {\n    A,\n}\n\n/// Other.\npub struct T;\n",
        scope: "enum E",
        head: "pub enum E",
        new_head: "pub(crate) enum E",
    },
    Kind {
        name: "variant",
        file: "pub enum E {\n    @A,\n    /// Other.\n    B,\n}\n",
        scope: "enum E",
        head: "A",
        new_head: "A2",
    },
    Kind {
        name: "field",
        file: "pub struct S {\n    @pub a: u8,\n    /// Other.\n    pub b: u8,\n}\n",
        scope: "struct S",
        head: "pub a",
        new_head: "pub(crate) a",
    },
    Kind {
        name: "impl",
        file: "pub struct S;\n\n@impl S {}\n\n/// Other.\npub struct T;\n",
        scope: "impl { S }",
        head: "impl S",
        new_head: "unsafe impl S",
    },
    Kind {
        name: "trait",
        file: "@pub trait T {}\n\n/// Other.\npub struct U;\n",
        scope: "trait T",
        head: "pub trait T",
        new_head: "pub(crate) trait T",
    },
    Kind {
        name: "mod",
        file: "@pub mod m {}\n\n/// Other.\npub struct U;\n",
        scope: "mod m",
        head: "pub mod m",
        new_head: "pub(crate) mod m",
    },
    Kind {
        name: "const",
        file: "@pub const C: u8 = 1;\n\n/// Other.\npub struct U;\n",
        scope: "const C",
        head: "pub const C",
        new_head: "pub(crate) const C",
    },
    Kind {
        name: "macro",
        file: "@macro_rules! mac {\n    () => {};\n}\n\n/// Other.\npub struct U;\n",
        scope: "macro mac",
        head: "() => {};",
        new_head: "() => { 1 };",
    },
    Kind {
        name: "statement",
        file: "pub fn f() {\n    @let x = 1;\n    // Other.\n    let y = 2;\n}\n",
        scope: "fn f",
        head: "x = 1",
        new_head: "x = 2",
    },
];

/// The docs and attributes above the node in the old tree.
const PREFIXES: [&[&str]; 8] = [
    &[],
    &["/// Doc."],
    &["#[old_attr]"],
    &["/// Doc.", "#[old_attr]"],
    &["// Plain."],
    &["// Plain.", "/// Doc."],
    &["// Plain.", "#[old_attr]"],
    &["// Plain.", "/// Doc.", "#[old_attr]"],
];

/// The plain comment of a prefix, and its new text for the `comment` statement.
const PLAIN: (&str, &str) = ("// Plain.", "// Changed.");

/// The forms of the `add`.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// `in SCOPE { add { #[new_attr] } }`.
    In,
    /// `add { #[new_attr] } before { NEXT }`, or `after { PREVIOUS }` for the last place.
    Anchor,
    /// The `in` form, and a rewrite of the head of the same node.
    WithHead,
    /// The `in` form, and a `comment` statement on the plain comment above the node.
    WithComment,
    /// No add: a `remove` of the old attribute, and a `comment` statement on the plain
    /// comment above it.
    Remove,
}

/// One cell of the table.
struct Cell<'a> {
    kind: &'a Kind,
    prefix: &'a [&'a str],
    at: usize,
    form: Form,
}

impl Cell<'_> {
    /// The text of the docs and attributes with the new attribute at `at`, or the old ones.
    fn above(&self, indent: &str, added: bool) -> String {
        let mut lines: Vec<&str> = self.prefix.to_vec();
        match (self.form, added) {
            (Form::Remove, true) => lines.retain(|line| *line != "#[old_attr]"),
            (_, true) => lines.insert(self.at, "#[new_attr]"),
            (_, false) => {}
        }
        if added && matches!(self.form, Form::WithComment | Form::Remove) {
            lines.iter_mut().filter(|line| **line == PLAIN.0).for_each(|line| *line = PLAIN.1);
        }
        lines.iter().flat_map(|line| [*line, "\n", indent]).collect()
    }

    fn indent(&self) -> &'static str {
        if self.kind.file.contains("    @") { "    " } else { "" }
    }

    fn trees(&self) -> (String, String) {
        let old = self.kind.file.replace('@', &self.above(self.indent(), false));
        let new = self.kind.file.replace('@', &self.above(self.indent(), true));
        let new = match self.form {
            Form::WithHead => new.replacen(self.kind.head, self.kind.new_head, 1),
            Form::In | Form::Anchor | Form::WithComment | Form::Remove => new,
        };
        (old, new)
    }

    fn intent(&self) -> String {
        let add = "add { #[new_attr] }";
        let comment = format!("comment \"{}\" => \"{}\"", &PLAIN.0[3..], PLAIN.1);
        match self.form {
            Form::In => format!("in {} {{ {add} }}", self.kind.scope),
            Form::WithComment => format!("in {} {{ {add} }}\n{comment}", self.kind.scope),
            Form::Remove => format!("in {} {{ remove {{ #[old_attr] }} }}\n{comment}", self.kind.scope),
            Form::WithHead => format!(
                "in {} {{ {add} }}\nreplace {{ {} }} => {{ {} }}",
                self.kind.scope, self.kind.head, self.kind.new_head
            ),
            Form::Anchor => match self.prefix.get(self.at) {
                Some(next) => format!("in {} {{ {add} before {{ {next}\n}} }}", self.kind.scope),
                None => format!("in {} {{ {add} after {{ {}\n}} }}", self.kind.scope, self.prefix[self.at - 1]),
            },
        }
    }

    /// The report of a cell that is not accepted, or `None`.
    fn fails(&self) -> Option<String> {
        let (old, new) = self.trees();
        let files = |text: &str| {
            let mut files = Files::default();
            files.texts.insert("src/lib.rs".to_string(), text.to_string().into());
            files
        };
        let intent = self.intent();
        let checked = Checker {
            old: &files(&old),
            new: &files(&new),
            text: &intent,
        }
        .run();
        (!checked.accepted).then(|| {
            format!(
                "{} prefix {:?} at {} {:?}:\n{intent}\n{}",
                self.kind.name, self.prefix, self.at, self.form, checked.text
            )
        })
    }

    /// True if the form fits the prefix: the anchor form needs an old doc or attribute as
    /// its anchor, the comment form needs a plain comment, and the remove form needs a plain
    /// comment and an old attribute (one cell for each prefix).
    fn fits(&self) -> bool {
        let plain = self.prefix.first() == Some(&PLAIN.0);
        let anchor = |at: usize| self.prefix.get(at).is_some_and(|line| *line != PLAIN.0);
        match self.form {
            Form::In | Form::WithHead => true,
            Form::Anchor => anchor(self.at) || (self.at == self.prefix.len() && self.at > 0 && anchor(self.at - 1)),
            Form::WithComment => plain,
            Form::Remove => plain && self.prefix.contains(&"#[old_attr]") && self.at == 0,
        }
    }

    /// Each cell whose form fits its prefix.
    fn all() -> Vec<Cell<'static>> {
        let forms = [Form::In, Form::Anchor, Form::WithHead, Form::WithComment, Form::Remove];
        KINDS
            .iter()
            .flat_map(|kind| PREFIXES.iter().map(move |prefix| (kind, *prefix)))
            .flat_map(|(kind, prefix)| (0..=prefix.len()).map(move |at| (kind, prefix, at)))
            .flat_map(|(kind, prefix, at)| {
                forms.iter().map(move |form| Cell {
                    kind,
                    prefix,
                    at,
                    form: *form,
                })
            })
            .filter(Cell::fits)
            .collect()
    }
}

#[test]
fn an_added_attribute_goes_to_its_place_for_each_kind_of_node_each_prefix_and_each_form() {
    let cells = Cell::all();
    let failed: Vec<String> = cells.iter().filter_map(Cell::fails).collect();
    assert!(
        failed.is_empty(),
        "{} of {} cells fail:\n{}",
        failed.len(),
        cells.len(),
        failed.join("\n")
    );
}
