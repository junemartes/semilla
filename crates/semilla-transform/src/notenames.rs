//! Rule 5 of the quality notes: a `…` on the new side of an `add` or a `replace` that covers a
//! new name that the intent file does not name.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::rs::{AstNode as _, SyntaxKind, ast};

use crate::elems::{El, Els};
use crate::intent::Op;
use crate::notes::{Note, NoteRule, Notes};

/// The written tokens of one statement in one new file, with the elements of the file.
struct Written<'a> {
    els: &'a Els,
    made: &'a [usize],
}

impl Written<'_> {
    /// True when the statement writes each token of the element.
    fn whole(&self, el: &El) -> bool {
        let count = self.made.partition_point(|i| *i < el.hi) - self.made.partition_point(|i| *i < el.lo);
        el.hi > el.lo && count == el.hi - el.lo
    }

    /// True when the statement writes the first token of the parent: the parent is new code.
    fn parent_new(&self, el: &El) -> bool {
        el.parent.is_some_and(|parent| self.made.binary_search(&self.els.list[parent].lo).is_ok())
    }

    /// The name of a new element at the top of the written run: a definition with a name (also inside a
    /// written impl, trait, or module), a field of an old struct, or the first name of the
    /// pattern of a `let`.
    fn name(&self, el: &El) -> Option<String> {
        let parent = el.parent.map(|parent| &self.els.list[parent]);
        let holder = parent.is_some_and(|parent| matches!(parent.kind, SyntaxKind::IMPL | SyntaxKind::TRAIT | SyntaxKind::MODULE));
        let first_name = || {
            let node = el.node.as_ref()?;
            let name = node.descendants().find(|node| node.kind() == SyntaxKind::NAME)?;
            Some(name.text().to_string())
        };
        let top = !self.parent_new(el);
        match el.kind {
            SyntaxKind::RECORD_FIELD | SyntaxKind::LET_STMT if top => first_name(),
            SyntaxKind::FN
            | SyntaxKind::STRUCT
            | SyntaxKind::ENUM
            | SyntaxKind::UNION
            | SyntaxKind::TRAIT
            | SyntaxKind::CONST
            | SyntaxKind::STATIC
            | SyntaxKind::TYPE_ALIAS
            | SyntaxKind::MACRO_RULES
            | SyntaxKind::MODULE
                if top || holder =>
            {
                el.label.split_once(' ').map(|(_, name)| name.to_string()).filter(|name| !name.is_empty())
            }
            _ => None,
        }
    }
}

impl Notes<'_> {
    /// Rule 5: an `add` or a `replace` whose new side has a `…` (or `$..`), and a new element
    /// that it writes whole at the top of its run (a definition with a name, a field of an old
    /// struct, the first name of a `let`) whose name the intent file does not write as code: no
    /// statement writes it, no comment or step text has it in backticks, and the `//` lines
    /// directly above the statement do not name it. The note lists the names.
    pub(crate) fn hidden_names(&self) -> Vec<Note> {
        let words = self.code_words();
        let cut = |text: &str| text.contains('…') || text.contains("$..");
        let stmts = self.stmts.iter().filter(|(_, stated)| match &stated.stmt.op {
            Op::Add { new, .. } | Op::Replace { new, .. } => cut(&new.text),
            _ => false,
        });
        stmts
            .filter_map(|(id, stated)| {
                let above = self.words_above(stated.stmt.line);
                let is_named = |name: &String| words.contains(name.as_str()) || above.contains(name.as_str());
                let names: BTreeSet<String> = self.new_names(*id).into_iter().filter(|name| !is_named(name)).collect();
                (!names.is_empty()).then(|| {
                    let list: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
                    let text = format!(
                        "the `…` of the new side covers new names that no statement and no comment of the file names: {}; name them in the statement or in a comment above it",
                        list.join(", ")
                    );
                    self.note(NoteRule::HiddenName, *id, text)
                })
            })
            .collect()
    }

    /// The names that the intent file writes as code: each word outside the `//` comments and
    /// the strings, and each word inside backticks.
    fn code_words(&self) -> BTreeSet<&str> {
        fn split(text: &str) -> impl Iterator<Item = &str> {
            text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        }
        let code = self.text.lines().map(|line| line.split("//").next().unwrap_or_default());
        let code = code.flat_map(|line| line.split('"').step_by(2).flat_map(split));
        let quoted = self.text.split('`').skip(1).step_by(2).flat_map(split);
        code.chain(quoted).collect()
    }

    /// The words of the run of `//` lines directly above line `line` (from 1) of the intent
    /// file.
    fn words_above(&self, line: usize) -> BTreeSet<&str> {
        let lines: Vec<&str> = self.text.lines().take(line.saturating_sub(1)).collect();
        let comments = lines.iter().rev().map(|line| line.trim_start()).take_while(|line| line.starts_with("//"));
        comments
            .flat_map(|line| line.split(|c: char| !(c.is_alphanumeric() || c == '_')))
            .filter(|word| !word.is_empty())
            .collect()
    }

    fn new_names(&self, stmt: usize) -> Vec<String> {
        let files = self.effects.made.get(&stmt).into_iter().flatten();
        let written = files.filter_map(|(file, made)| {
            Some(Written {
                els: self.pairs.new_els.get(file)?,
                made,
            })
        });
        written
            .flat_map(|written| {
                written
                    .els
                    .list
                    .iter()
                    .filter(|el| written.whole(el))
                    .filter_map(|el| written.name(el))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Rule 8: a `rename a => b` (with no kind, or with a kind) that writes no name of a
    /// definition, where the old tree has an item `b` of that kind and the new tree still has
    /// an item `a`: no name changes, a use of `a` becomes a use of the item `b`.
    pub(crate) fn no_renames(&self) -> Vec<Note> {
        let renames = self.stmts.iter().filter_map(|(id, stated)| match &stated.stmt.op {
            Op::Rename { kind, from, to } => Some((*id, kind.as_deref(), from, to)),
            _ => None,
        });
        renames
            .filter(|(id, kind, from, to)| {
                !self.names_a_definition(*id) && Notes::has_item(&self.pairs.old_els, (*kind, to)) && Notes::has_item(&self.pairs.new_els, (*kind, from))
            })
            .map(|(id, _, from, to)| {
                let text = format!(
                    "the old tree has an item `{to}` and the new tree still has the item `{from}`: no name changes, a use of `{from}` becomes a use of a different item; write each use as a change: `replace {{ {from} }} => {{ {to} }}` (or `rewrite` for each site in the scope)"
                );
                self.note(NoteRule::NoRename, id, text)
            })
            .collect()
    }

    /// True when a new token that the statement writes is the name of a definition (a `NAME`
    /// node: an item, a field, a local binding): the statement renames a thing.
    fn names_a_definition(&self, stmt: usize) -> bool {
        let made = self.effects.made.get(&stmt).into_iter().flatten();
        let names = made.filter_map(|(file, list)| Some((self.pairs.map.new.get(file)?, list)));
        names
            .flat_map(|(src, list)| list.iter().map(move |i| (src, *i)))
            .any(|(src, i)| src.nodes_at(i).iter().any(|(end, kind)| *end == i + 1 && *kind == SyntaxKind::NAME))
    }

    /// True when the elements of a side have an item named `name`, of the kind `kind` when
    /// the kind is given.
    fn has_item(els: &BTreeMap<String, Els>, (kind, name): (Option<&str>, &str)) -> bool {
        let named = |label: &str| {
            label
                .split_once(' ')
                .is_some_and(|(word, rest)| rest == name && kind.is_none_or(|kind| kind == word))
        };
        (els.values().flat_map(|els| els.list.iter())).any(|el| ast::Item::can_cast(el.kind) && named(&el.label))
    }
}
