//! [R123-1] The compare of an entry with no MIR element of its own (design 123).
//!
//! An entry whose nodes own no MIR element (R111.2-1: a changed inner item, an added or a
//! removed node with no element) has no compare of its own, and the same is true for a `use`
//! line whose reader has a MIR change (R111.2-2). When the body that holds the node, or the body
//! that reads the line, has a MIR change, the tag of such an entry is never "code equal": the
//! result is "no compare", and the note of the entry gives the compare of the body. When a name
//! of that body resolves to a different definition in the two versions, and the `use` line
//! imports the parent of the old or of the new definition (the name record of the compiler), the
//! note names the two targets.
//!
//! [R123-2] An entry whose body has a MIR change (its first `equivalence:` line) has no tag
//! "code equal": the tag and the line come from one value.
//!
//! [R123-4] A changed inner item never gets the doubt rule: it owns no element of the body.
//! An entry with no MIR element of its own has no compare of its own also when the doubt rule
//! gives it the compare of its body (`code different`).
//!
//! [R123-6] An entry with no MIR element of its own keeps "syntax only" (the result `no code`)
//! when each compiled difference of its body has a cause that is not this entry (`other`).
//!
//! [R123-7] An attribute entry whose changed lines are each in a lint level attribute of the
//! compiler (the name record: `AttributeKind::LintCheck`) keeps "syntax only" (the result
//! `no code`) also when its body has a MIR change: the attribute sets only the level of a lint.
//!
//! [R123-3] Code that no checked configuration compiles is never "syntax only": the entry is a
//! real edit, and its check names the condition and the option that checks it.
//!
//! [R128-12] An entry "same code" proves that its edit keeps the MIR text. When a body of the
//! entry has a MIR change with the same MIR text (a definition that the text names changes),
//! the check says the two parts: what the entry proves, and that the body changes through a
//! definition that its text names.

use semilla_core::namerec::{Def, Target};
use semilla_core::{Category, Compare, EntryKind, Fact, Position};
use semilla_syntax::Workspace;

/// [R111.2-1] The words of the check of a node that owns no MIR element (R123-1 reads them).
const OWN_CODE_WORDS: &str = "no compare of its own code";

mod imports;
mod other;

/// [R123-1] The rule of the compare of an entry with no MIR element of its own.
pub(crate) const RULE_OWN_COMPARE: &str = "R123-1";

/// The start of the `equivalence:` line of a body with equal MIR.
const EQUAL_BODY: &str = "equivalent";

/// The start of the `equivalence:` line of a body with a MIR change.
const CHANGED_BODY: &str = "MIR changes";

/// [R123-6] The end of the `equivalence:` line of an entry whose body has a MIR change.
const BODY_CHANGES: &str = "the body: MIR changes";

/// [R128-12] The check words of an entry "same code" whose body changes through a definition
/// that its text names.
const KEPT_TEXT: &str = "the edit keeps the MIR text; a body of the entry changes through a definition that its text names (its `equivalence:` line)";

/// [R123-2] The rule of a tag that follows the `equivalence:` line of its entry.
pub(crate) const RULE_TAG: &str = "R123-2";

/// [R123-7] The rule of an attribute entry with only lint level attributes.
pub(crate) const RULE_LINT_LEVEL: &str = "R123-7";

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
            // [R123-4] An entry with no MIR element of its own has no compare of its own also
            // when the doubt rule gives it the compare of its body (`code different`).
            .filter(|(_, fact)| fact.compare == Compare::CodeEqual || (fact.compare == Compare::CodeDifferent && fact.check.contains(OWN_CODE_WORDS)))
            .filter_map(|(index, fact)| self.note(fact, outcome).map(|note| (index, note)))
            .collect();
        for (index, (compare, note)) in notes {
            let fact = &mut outcome.report.facts[index];
            fact.compare = compare;
            fact.note = Some(fact.note.take().map_or_else(|| note.clone(), |old| format!("{old}; {note}")));
        }
        outcome.report.facts.iter_mut().for_each(Self::inactive);
        let flow = outcome.report.flow.as_ref();
        for fact in &mut outcome.report.facts {
            Self::kept_text(fact, flow);
        }
    }

    /// [R128-12] The check of an entry "same code" (R90.2-1) with a body whose MIR text is equal
    /// and whose named definitions change: the edit keeps the MIR text, and the body changes
    /// through a definition that its text names.
    fn kept_text(fact: &mut Fact, flow: Option<&semilla_core::report::FlowReport>) {
        let words = format!("{CHANGED_BODY}: {}", crate::equiv::SAME_TEXT);
        let changes = flow
            .and_then(|flow| flow.equivalence.get(&fact.id))
            .is_some_and(|lines| lines.iter().any(|line| line.contains(&words)));
        let head = fact.check.get(..fact.check_head).unwrap_or_default();
        if fact.kind != Some(EntryKind::SameCode) || !changes || !head.ends_with(super::SAME_WORDS) {
            return;
        }
        let rest = fact.check.get(fact.check_head..).unwrap_or_default().to_string();
        let head = format!("{}{KEPT_TEXT}", &head[..head.len() - super::SAME_WORDS.len()]);
        fact.check_head = head.len();
        fact.check = format!("{head}{rest}");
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
        // The result `code equal` is true when the body of the entry has equal MIR: the body has
        // each use of the node. Only a body with a MIR change contradicts it.
        let line = outcome
            .report
            .flow
            .as_ref()
            .and_then(|flow| flow.equivalence.get(&fact.id))
            .and_then(|lines| lines.first())
            .filter(|line| !line.starts_with(EQUAL_BODY));
        // [R123-8] A `use` line that gives the same names changes no name of its scope: a MIR
        // change of its body has another cause.
        if fact.check.starts_with(imports::SAME_NAMES) {
            return line.map(|line| {
                (
                    Compare::NoCode,
                    format!(
                        "no code: the line gives the same names in the two versions, so the compare of `{item}` ({line}) has another cause ({})",
                        imports::RULE_IMPORT_NAMES
                    ),
                )
            });
        }
        if fact.check.contains(OWN_CODE_WORDS) {
            let calls = self.calls(&Places { body: item, line: item });
            return Some((
                Compare::NoCompare,
                format!("{}; the compare of `{item}` that holds it: {}{calls}", Self::start(), line?),
            ));
        }
        // [R123-2] The tag and the `equivalence:` line of an entry come from one value. The
        // result of a pair (a rename, a move) is the compare under the name map, and its tag
        // gives the count of the bodies that differ (R120.3-1).
        let pair = matches!(fact.category, Category::Rename | Category::Move) && matches!(fact.kind, Some(EntryKind::Rename | EntryKind::Move));
        // [R123-6] An edit with no MIR element of its own that can change the compiled code (an
        // attribute, a visibility: not a doc text and not a layout) has no compare of its own
        // also when only the part of the body says that the MIR changes.
        let changes = |line: &&String| {
            line.starts_with(CHANGED_BODY)
                || (fact.syntax_only && !matches!(fact.category, Category::Docs | Category::Layout) && line.ends_with(BODY_CHANGES))
        };
        if let Some(line) = line.filter(|line| !pair && changes(line)) {
            // [R123-6] An edit with no compiled form keeps "syntax only" when each compiled
            // difference of its body has a cause that is not this entry.
            let causes = other::OtherCauses {
                bodies: &outcome.bodies,
                calls: outcome.macros.as_ref().map_or(&[], |macros| macros.calls.as_slice()),
            };
            if let Some(note) = causes.note(item).filter(|_| fact.syntax_only) {
                return Some((Compare::NoCode, note));
            }
            if fact.syntax_only && fact.category == Category::Attribute && self.lint_levels_only(fact) {
                return Some((
                    Compare::NoCode,
                    format!(
                        "no code: the compiler parses each changed attribute of the entry as a lint level attribute: it sets only the level of a lint, and no pass after the lint pass reads it, so the MIR change of `{item}` has another cause ({RULE_LINT_LEVEL})"
                    ),
                ));
            }
            return Some((
                Compare::NoCompare,
                format!("no compare: the compare of the body of the entry gives {line} ({RULE_TAG})"),
            ));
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

    /// [R123-7] True if each changed line of the entry has its text in a lint level attribute
    /// of the name record of its tree. `false` with no record, or with no line.
    fn lint_levels_only(&self, fact: &Fact) -> bool {
        let mut seen = false;
        let all = fact.positions.iter().all(|position| {
            let tree = self.trees[usize::from(!position.old)];
            self.lines(position).all(|(file, at, line)| {
                let Some(first) = line.find(|c: char| !c.is_whitespace()) else {
                    return true;
                };
                seen = true;
                tree.names
                    .get()
                    .is_some_and(|names| names.lint_level_at(file, at + first, at + line.trim_end().len()))
            })
        });
        all && seen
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
