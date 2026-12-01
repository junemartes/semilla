//! [R126-2] The name of an item below a name with more than one definition, in the message of
//! a statement. The item tree names each definition by a number (`k::word#1`); the record of
//! the compiler names the definition that the checked configuration compiles, with the
//! condition of its `cfg`, and each definition that a false `cfg` removes, with its condition.
//! A message names the item by the path of the source and the definition by its condition and
//! its line.

use std::collections::BTreeSet;

use semilla_core::front::{Definitions, FrontState, OffItem};
use semilla_syntax::Workspace;

/// The rule of the name of a definition in a message.
const RULE: &str = "R126-2";

/// The trees of the two versions, with the front end record of each one.
pub(crate) struct Named<'a> {
    pub(crate) trees: [&'a Workspace; 2],
}

/// One code part of a message: its text, and the notes of the definitions that it names.
struct Part {
    text: String,
    notes: Vec<String>,
}

impl Named<'_> {
    /// [R121-2] [R126-2] The conditions of the definitions that a false `cfg` removes, for a
    /// name that the compiled definition does not have: one condition as `` `cfg(C)` ``; more
    /// than one, each with the place of its condition.
    pub(crate) fn conditions(&self, side: usize, off: &[OffItem]) -> String {
        match off {
            [one] => format!("`cfg({})`", one.cfg),
            _ => off
                .iter()
                .map(|one| match self.line(side, &one.file, one.start) {
                    Some(line) => format!("`cfg({})` at {}:{line}", one.cfg, one.file),
                    None => format!("`cfg({})`", one.cfg),
                })
                .collect::<Vec<_>>()
                .join(", "),
        }
    }

    /// The line (from 1) of a byte of a file of a tree.
    fn line(&self, side: usize, file: &str, start: usize) -> Option<usize> {
        Some(self.trees[side].rust_files.get(file)?.get(..start)?.matches('\n').count() + 1)
    }

    /// The messages of the statements of a report: the check and the cause of each statement,
    /// the result of each fact of the agent, and the detail of each claim of the intent files.
    pub(crate) fn report(&self, report: &mut semilla_core::StepReport) {
        let texts = report
            .method_calls
            .iter_mut()
            .flat_map(|entry| [&mut entry.check, &mut entry.cause])
            .chain(report.agent_facts.iter_mut().map(|fact| &mut fact.result))
            .chain(report.intent_claims.iter_mut().map(|claim| &mut claim.detail));
        texts.for_each(|text| *text = self.text(text));
    }

    /// The text of a message with each item path of the item tree through a definition of a
    /// name with more than one definition written as the path of the source, and one note at
    /// the end for each such definition: its condition, its line, and if the checked
    /// configuration compiles it. A text with no such path stays as it is.
    pub(crate) fn text(&self, text: &str) -> String {
        if !text.contains('#') {
            return text.to_string();
        }
        let parts: Vec<Part> = text
            .split('`')
            .enumerate()
            .map(|(index, part)| {
                if index % 2 == 1 {
                    self.code(part)
                } else {
                    Part {
                        text: part.to_string(),
                        notes: Vec::new(),
                    }
                }
            })
            .collect();
        let mut seen = BTreeSet::new();
        let notes: Vec<&String> = parts.iter().flat_map(|part| &part.notes).filter(|note| seen.insert(*note)).collect();
        let joined = parts.iter().map(|part| part.text.as_str()).collect::<Vec<_>>().join("`");
        if notes.is_empty() {
            return joined;
        }
        let notes: Vec<&str> = notes.iter().map(|note| note.as_str()).collect();
        format!("{joined}; {} ({RULE})", notes.join("; "))
    }

    /// One code part: an item path of the item tree, with an anchor after it (`k::m#1::f/S0`).
    fn code(&self, part: &str) -> Part {
        let (item, anchor) = part.split_once('/').unwrap_or((part, ""));
        let found = [1, 0].into_iter().find_map(|side| {
            let tree = self.trees[side];
            tree.items.contains_key(item).then_some(())?;
            let state = tree.front.get()?;
            let FrontState::Index(index) = &*state else { return None };
            let notes = self.notes(side, item, |module, name| index.definitions(module, name).as_ref().map(Self::owned));
            (!notes.is_empty()).then_some(notes)
        });
        let Some(notes) = found else {
            return Part {
                text: part.to_string(),
                notes: Vec::new(),
            };
        };
        let written = item
            .split("::")
            .map(|segment| segment.split('#').next().unwrap_or(segment))
            .collect::<Vec<_>>()
            .join("::");
        Part {
            text: if anchor.is_empty() { written } else { format!("{written}/{anchor}") },
            notes,
        }
    }

    /// The definitions of the record as owned values (the index lives in a cell of the tree).
    fn owned(found: &Definitions<'_>) -> Owned {
        Owned {
            compiled: found
                .compiled
                .iter()
                .map(|item| (item.file.clone(), item.line, item.cfg.clone()))
                .collect(),
            off: found.off.iter().map(|off| (off.file.clone(), off.start, off.cfg.clone())).collect(),
        }
    }

    /// The note of each segment of an item path that names one of more than one definition.
    fn notes(&self, side: usize, item: &str, definitions: impl Fn(&str, &str) -> Option<Owned>) -> Vec<String> {
        let segments: Vec<&str> = item.split("::").collect();
        (1..segments.len())
            .filter(|at| segments[*at].contains('#'))
            .filter_map(|at| {
                let module = segments[..at]
                    .iter()
                    .map(|segment| segment.split('#').next().unwrap_or(segment))
                    .collect::<Vec<_>>()
                    .join("::");
                let name = segments[at].split('#').next()?;
                let found = definitions(&module, name)?;
                self.note(side, &segments[..=at].join("::"), &format!("{module}::{name}"), &found)
            })
            .collect()
    }

    /// The note of one definition: the node of the item tree at `node` is the compiled item of
    /// the record, or a definition that a false `cfg` removes, by its file and its lines.
    fn note(&self, side: usize, node: &str, written: &str, found: &Owned) -> Option<String> {
        let tree = self.trees[side];
        let own = tree.items.get(node)?;
        let lines = own.line_start..=own.line_end;
        let condition = |cfg: &Option<String>| cfg.as_ref().map_or_default(|cfg| format!(" with `cfg({cfg})`"));
        if let Some((file, line, cfg)) = found.compiled.iter().find(|(file, line, _)| *file == own.file && lines.contains(line)) {
            return Some(format!(
                "`{written}` is the definition at {file}:{line}{}, the one that the checked configuration compiles",
                condition(cfg)
            ));
        }
        found.off.iter().filter(|(file, _, _)| *file == own.file).find_map(|(file, start, cfg)| {
            let line = self.line(side, file, *start)?;
            lines.contains(&line).then(|| {
                format!("`{written}` is the definition at {file}:{line}, which a false `cfg` removes in each checked configuration: `cfg({cfg})`")
            })
        })
    }
}

/// The definitions of a name: each compiled item (its file, its line, and its condition) and
/// each definition that a false `cfg` removes (its file, the byte of its condition, and the
/// condition).
struct Owned {
    compiled: Vec<(String, usize, Option<String>)>,
    off: Vec<(String, usize, String)>,
}
