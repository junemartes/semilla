//! [R123-1] The compare of an entry with no MIR element of its own (design 123).
//!
//! An entry whose nodes own no MIR element (R111.2-1: a changed inner item, an added or a
//! removed node with no element) has no compare of its own, and the same is true for a `use`
//! line whose reader has a MIR change (R111.2-2): the result is "no compare", and the note of the
//! entry names the reader. When a name of that reader resolves to a different definition in the
//! two versions, and the `use` line imports the parent of the old or of the new definition (the
//! name record of the compiler), the note names the two targets.
//!
//! [R123-3] Code that no checked configuration compiles is never "syntax only": the entry is a
//! real edit, and its check names the condition and the option that checks it.
//!
//! The rules that read the compare of the body that holds a node (R123-2, R123-4, R123-6,
//! R123-7, R128-12) wait for the `equivalence:` line of the step: a step has none.

use semilla_core::namerec::{Def, Target};
use semilla_core::{Category, Compare, Fact, Position};
use semilla_syntax::Workspace;

/// [R111.2-1] The words of the check of a node that owns no MIR element (R123-1 reads them).
const OWN_CODE_WORDS: &str = "no compare of its own code";

mod imports;

/// [R123-1] The rule of the compare of an entry with no MIR element of its own.
pub(crate) const RULE_OWN_COMPARE: &str = "R123-1";

/// [R123-3] The rule of an entry of code that no checked configuration compiles.
pub(crate) const RULE_INACTIVE: &str = "R123-3";

/// [R123-1] The compare of the entries with no MIR element of their own, for the two trees of a step.
pub(crate) struct OwnCompare<'a> {
    pub(crate) trees: [&'a Workspace; 2],
}

/// The places of one compare: the body with the compare, and the item whose names a `use` line
/// gives (the body itself for an inner `use` line), by their paths in the two trees.
struct Places<'a> {
    body: &'a str,
    line: &'a str,
}

impl OwnCompare<'_> {
    /// Gives each entry with no compare of its own the result "no compare" and the note of the
    /// compare of its body. It runs after the kinds of the map (`diffmap::entries`).
    pub(crate) fn apply(&self, outcome: &mut crate::StepOutcome) {
        self.imports(&mut outcome.report.facts);
        let notes: Vec<(usize, (Compare, String))> = outcome
            .report
            .facts
            .iter()
            .enumerate()
            .filter(|(_, fact)| fact.compare == Compare::CodeEqual)
            .filter_map(|(index, fact)| self.note(fact, outcome).map(|note| (index, note)))
            .collect();
        for (index, (compare, note)) in notes {
            let fact = &mut outcome.report.facts[index];
            fact.compare = compare;
            fact.note = Some(fact.note.take().map_or_else(|| note.clone(), |old| format!("{old}; {note}")));
        }
        outcome.report.facts.iter_mut().for_each(Self::inactive);
    }

    /// [R123-3] An entry of code that no checked configuration compiles has no mark "syntax
    /// only": the code has a compiled form in the configuration that compiles it. Its check
    /// gives the words of the spotlight of inactive code (the condition of the compiler, and the
    /// option that checks it) when the entry has the spotlight.
    fn inactive(fact: &mut Fact) {
        let off = fact
            .note
            .as_deref()
            .is_some_and(|note| note.contains(crate::uncompiled::NO_CONFIGURATION));
        if !fact.syntax_only || fact.compare != Compare::NoCompare || !off {
            return;
        }
        let words = fact
            .spotlight_why
            .as_deref()
            .and_then(|why| why.strip_prefix(crate::uncompiled::START))
            .unwrap_or(crate::uncompiled::NO_CONFIGURATION);
        let rest = fact.check.get(fact.check_head..).unwrap_or_default().to_string();
        let head = format!("{RULE_INACTIVE}, {words}");
        fact.check_head = head.len();
        fact.check = format!("{head}{rest}");
        fact.syntax_only = false;
    }

    /// The start of the note of an entry with no compare of its own.
    fn start() -> String {
        format!("no compare: the entry has no MIR element of its own ({RULE_OWN_COMPARE})")
    }

    /// The note of an entry with no compare of its own, or of an entry whose body has a MIR
    /// change, or `None` for each other entry.
    fn note(&self, fact: &Fact, outcome: &crate::StepOutcome) -> Option<(Compare, String)> {
        let item = fact.at.as_ref()?.item.as_str();
        // The step has no compare of the body that holds a node (no `equivalence:` line). So a
        // `use` line that gives the same names (R123-8) and a node that owns no MIR element have
        // no note.
        if fact.check.starts_with(imports::SAME_NAMES) || fact.check.contains(OWN_CODE_WORDS) {
            return None;
        }
        if fact.category != Category::Import {
            return None;
        }
        let reader = changed_reader(fact, outcome)?;
        let calls = self.calls(&Places { body: reader, line: item });
        Some((
            Compare::NoCompare,
            format!("{}; the compiled code of `{reader}` that reads it changes{calls}", Self::start()),
        ))
    }

    /// The lines of a position in the text of its tree: the file, the byte offset of the line,
    /// and the line.
    fn lines<'b>(&'b self, position: &'b Position) -> impl Iterator<Item = (&'b str, usize, &'b str)> {
        let tree = self.trees[usize::from(!position.old)];
        let text = tree.rust_files.get(&position.file).map_or("", String::as_str);
        text.split_inclusive('\n')
            .scan(0, |start, line| {
                let at = *start;
                *start += line.len();
                Some((at, line))
            })
            .enumerate()
            .filter(move |(index, _)| (position.start..=position.end).contains(&(index + 1)))
            .map(|(_, found)| found)
            .map(move |(at, line)| (position.file.as_str(), at, line))
    }

    /// The definitions that the names in the place of an item resolve to, by the name record of
    /// one tree (in the order of the place). `None`: the tree has no record, or no item has the
    /// path.
    fn resolved(&self, side: usize, path: &str) -> Option<Vec<Def>> {
        let tree = self.trees[side];
        let names = tree.names.get()?;
        let (file, start, end) = tree.item_place(tree.items.get(path)?)?;
        Some(
            names
                .targets_in(&file, start, end)
                .filter_map(|(_, _, target)| match target {
                    Target::Def(at) => names.defs.get(at).cloned(),
                    Target::Local => None,
                })
                .collect(),
        )
    }

    /// The text of the calls of a body that resolve to a different definition in the two
    /// versions, where the `use` line imports the parent of the old or of the new definition:
    /// "; the `use` line changes the target of `m`: `a::T1::m` → `a::T2::m` (the name record)".
    /// Empty when no name changes its target, or when a tree has no record.
    fn calls(&self, places: &Places) -> String {
        let resolved = |path: &str| [0, 1].map(|side| self.resolved(side, path));
        let ([Some(old), Some(new)], [Some(old_line), Some(new_line)]) = (resolved(places.body), resolved(places.line)) else {
            return String::new();
        };
        let only = |side: &[Def], other: &[Def]| -> Vec<Def> {
            side.iter()
                .filter(|def| !other.iter().any(|known| known.path == def.path))
                .cloned()
                .collect()
        };
        let (gone, come) = (only(&old, &new), only(&new, &old));
        // The parent of a definition is imported by one line and not by the other.
        let imported = |def: &Def, by: &[Def], not: &[Def]| {
            let parent = def.path.rsplit_once("::").map_or("", |(parent, _)| parent);
            by.iter().any(|known| known.path == parent) && !not.iter().any(|known| known.path == parent)
        };
        let mut pairs: Vec<String> = gone
            .iter()
            .flat_map(|a| come.iter().filter(move |b| b.name == a.name && b.kind == a.kind).map(move |b| (a, b)))
            .filter(|(a, b)| imported(a, &old_line, &new_line) || imported(b, &new_line, &old_line))
            .map(|(a, b)| format!("`{}`: `{}` → `{}`", a.name, a.path, b.path))
            .collect();
        pairs.dedup();
        if pairs.is_empty() {
            return String::new();
        }
        format!(
            "; the `use` line changes the target of {} (the name record, {RULE_OWN_COMPARE})",
            pairs.join(", ")
        )
    }
}

/// [R111.2-2] The first reader of a changed `use` line (a body that the check of the entry names
/// with the words "reached from") whose compiled code differs, or `None`.
fn changed_reader<'a>(fact: &Fact, outcome: &'a crate::StepOutcome) -> Option<&'a str> {
    if fact.category != Category::Import {
        return None;
    }
    let (_, reached) = fact.check.split_once("reached from ")?;
    let names: Vec<&str> = reached.split('`').skip(1).step_by(2).collect();
    outcome
        .bodies
        .iter()
        .filter(|body| !matches!(body.status, crate::BodyStatus::Equal { .. }))
        .map(|body| body.name.as_str())
        .find(|body| names.contains(body))
}
