//! The cause of each compiled difference of a step (design 106.22).
//!
//! A compiled difference is one body whose compiled code differs between the two versions: a
//! changed body, an added body, or a removed body. Each difference has one class:
//!
//! 1. direct: an edit of the step is in the body, so an entry of the map has its region;
//! 2. indirect: the body has no edit, and the dependence data of the step names the entries
//!    that can cause it (a changed callee, a changed symbol, a changed macro);
//! 3. no cause in the source: the body has no edit, no entry can cause it, and a build input
//!    changes (a manifest, a lock file, a tool chain file, the build configuration).
//!
//! A difference that is in none of the three classes has the mark "no class": it is a defect
//! of the map, and its count must be zero.

use serde::{Deserialize, Serialize};

/// The class of the cause of one compiled difference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CauseClass {
    #[default]
    Direct,
    Indirect,
    Build,
    /// No class: no edit in the body, no entry, and no build input can cause it.
    Unknown,
}

impl CauseClass {
    /// The words of the class in the list of the differences.
    fn words(self) -> &'static str {
        match self {
            CauseClass::Direct => "direct",
            CauseClass::Indirect => "indirect",
            CauseClass::Build => "no cause in the source",
            CauseClass::Unknown => "no class",
        }
    }
}

/// One compiled difference and its cause.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledDifference {
    /// The body in the output and its place (`FILE:LINE`, or `no place`).
    pub body: String,
    pub place: String,
    pub class: CauseClass,
    /// The ids of the entries that cause the difference: the entries of the edits in the body,
    /// the entries that the dependence data names, or the entries of the changed build inputs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub causes: Vec<String>,
    /// The dependence that names the causes, or the build input that changes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// [R111.9-2] For a direct difference: the entries of the body with the class "indirect"
    /// (compiled code that changes with no edit at its place, R92.4-1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indirect_parts: Vec<String>,
    /// [R139-1] [R139-2] The places of the body from the records of the driver: the lines of its
    /// definition on each side where it is, and the lines of the outermost macro call of a body
    /// from a macro expansion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<crate::treejudge::Lines>,
    /// [R139-3] The changed definitions that the body names by reference, each with a compiled
    /// difference of its own (the links of the chain of R128-4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<String>,
    /// [R147-4] For a body that a macro call makes: the call. Such a body is never in a
    /// statement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<MadeBy>,
}

/// [R147-4] The outermost macro call of a body that a macro makes, on one side: true for the old
/// tree, the file, and the byte range of the call.
pub type CallPlace = (bool, String, (usize, usize));

/// [R147-4] The macro call that makes a body: the index of its changed pair of calls in
/// [`CompiledCauses::calls`], or `None` when the expansion of the call is equal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeBy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<usize>,
}

/// [R147-5] One pair of macro calls whose expansion changes (R147-3), for the note of the
/// judgment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedCall {
    /// The call as the source writes it: `make!`, `#[derive(Named)]`.
    pub call: String,
    /// The place of the call: `FILE:LINE`, with the old place when it changes, or `(added)`,
    /// `(removed)`.
    pub place: String,
    /// The place for the command that prints the two texts.
    pub command: String,
    /// The lines of the call on each side where it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<crate::treejudge::Lines>,
    /// `changed`, `added`, or `removed`.
    pub expansion: String,
    /// [R147-2] The direct changes: each statement with its kind in words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub direct: Vec<(usize, String)>,
    /// The count of the items that the new call makes, and the made items that are new or
    /// removed.
    pub items: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub new_items: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_items: Vec<String>,
    /// [R147-3] The changed definitions of the chain of the call that the record names, each
    /// with its cause.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub record: Vec<String>,
    /// [R147-3] "only the context of the call changes: …", or "only the position changes".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// [R147-4] The bodies that the call makes with a compiled difference.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<String>,
}

impl ChangedCall {
    /// [R147-5] The text of the note of the call.
    #[must_use]
    pub fn note(&self, step: usize) -> String {
        let direct = if self.direct.is_empty() {
            "no direct change".to_string()
        } else {
            let list: Vec<String> = self.direct.iter().map(|(statement, kind)| format!("[{statement}] {kind}")).collect();
            format!("after {}", list.join("; "))
        };
        let mut parts = vec![
            format!("macro call `{}` at {}: expansion {}, {direct}", self.call, self.place, self.expansion),
            format!("makes {} item(s)", self.items),
        ];
        let named = |word: &str, names: &[String]| {
            let names: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
            format!("{word} {}", names.join(", "))
        };
        if !self.new_items.is_empty() {
            parts.push(named("new", &self.new_items));
        }
        if !self.removed_items.is_empty() {
            parts.push(named("removed", &self.removed_items));
        }
        if !self.record.is_empty() {
            parts.push(format!("changed definitions: {}", self.record.join("; ")));
        }
        parts.extend(self.context.clone());
        if !self.bodies.is_empty() {
            parts.push(named("made bodies with a compiled difference:", &self.bodies));
        }
        parts.push(format!("texts: `{}`", crate::budget::expansion_command(&self.command, step)));
        parts.join("; ")
    }
}

impl CompiledDifference {
    /// The line of the difference: ``indirect: `shop::bill` (src/lib.rs:4): possible cause f2
    /// (it calls a changed body)``.
    fn line(&self) -> String {
        let causes = match (self.class, self.causes.is_empty()) {
            (CauseClass::Unknown, _) => "no edit in the body, and the dependence data names no entry and no build input (R106.22-1)".to_string(),
            (_, true) => self.by.clone(),
            (CauseClass::Build, false) => format!("{} ({})", self.by, self.causes.join(", ")),
            (_, false) => format!("possible cause {} ({})", self.causes.join(", "), self.by),
        };
        format!("{}: `{}` ({}): {causes}", self.class.words(), self.body, self.place)
    }
}

/// The most lines of one class in a short output.
const CLASS_LINES: usize = 3;

/// [R106.23-1] The class of a mismatch of the map check: the condition of the theory "each
/// changed line has a syntax match, so the compiled code has no mismatch" that fails.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MismatchClass {
    /// A build script or a procedural macro reads an input outside the tree, or a dependency
    /// version resolves in two ways.
    BuildInput,
    /// An entry "syntax only" whose compiled code changes.
    WrongKind,
    /// A pair of items whose compiled code fits a different partner.
    WrongPartner,
    /// A compiled difference with no place in the map, or two answers for one place.
    #[default]
    Defect,
}

impl MismatchClass {
    /// The words of the class in the line of a mismatch.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            MismatchClass::BuildInput => "a build input outside the diff",
            MismatchClass::WrongKind => "a line matched with a wrong kind",
            MismatchClass::WrongPartner => "a line matched with a wrong partner",
            MismatchClass::Defect => "a defect of Semilla",
        }
    }
}

/// [R106.23-1] One mismatch of the map check: the part of the check (1: outside the map, 2:
/// inside an entry, 3: the pairing, 4: one answer for one place), the class, and the text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mismatch {
    pub part: u8,
    pub class: MismatchClass,
    pub text: String,
}

impl Mismatch {
    /// The line of the mismatch: `! map check mismatch (part 2, a line matched with a wrong
    /// kind): …`.
    #[must_use]
    pub fn line(&self) -> String {
        format!("! map check mismatch (part {}, {}): {}", self.part, self.class.words(), self.text)
    }
}

/// The compiled differences of a step with their causes (R106.22-1), and the result of the map
/// check (R106.23-1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledCauses {
    pub differences: Vec<CompiledDifference>,
    /// [R106.23-1] The mismatches of the map check. A mismatch rejects nothing and changes no
    /// entry: it is an alarm, and its normal count is zero.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mismatches: Vec<Mismatch>,
    /// [R106.23-2] The statements that the compiled check finds false: their places go back to
    /// Semilla, so the map of the full run can differ from the map of pass A.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub false_statements: Vec<String>,
    /// [R140-2] For a step with a tree intent file: each body with equal compiled code that a pair
    /// of a statement is inside, with its proof.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equal: Vec<EqualBody>,
    /// [R141-1] Each pair of bodies that the compare of the step compares, with its verdict and
    /// its graph changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pairs: Vec<BodyPair>,
    /// [R142-7] For a step with a tree intent file: the places of each changed definition with
    /// no compiled difference of its own (a type, a field, a variant, a constant, a static) that
    /// a compiled difference names, from the records of the compiler on each side.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub definitions: std::collections::BTreeMap<String, Definition>,
    /// [R147-5] For a step with a tree intent file: each pair of macro calls whose expansion
    /// changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<ChangedCall>,
}

/// [R142-7] A changed definition with no compiled difference of its own, from the records of
/// the compiler on each side.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Definition {
    /// The lines of its definitions.
    pub places: Vec<crate::treejudge::Lines>,
    /// The definitions that the names in its places resolve to (the value of a constant can
    /// change by a changed `const fn` that it calls).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

/// [R141-1] One pair of bodies of the compare of a step: an old body and a new body (one side
/// only for an added or a removed body). The two bodies are the name after the renames and the
/// places of the records of the driver on each side. The compare of the two bodies is a function
/// of the two bodies and of the pairs of the definitions that the old body names.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BodyPair {
    pub name: String,
    pub places: Vec<crate::treejudge::Lines>,
    /// The pairs of the definitions that the old body names (`OLD → NEW`), from the rename map
    /// of the compare.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// `equal`, `equal MIR text, compiled code differs`, `different`, `added`, or `removed`.
    pub verdict: String,
    /// The graph changes: a line for each changed point and each arrow that is not shared.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graph: Vec<String>,
}

/// [R140-2] A body with equal compiled code at the pairs of a tree intent file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EqualBody {
    pub body: String,
    pub place: String,
    pub places: Vec<crate::treejudge::Lines>,
    /// The proof: `equal MIR text`, or the result of the equivalence check.
    pub proof: String,
}

impl CompiledCauses {
    /// The count of the differences of one class.
    #[must_use]
    pub fn count(&self, class: CauseClass) -> usize {
        self.differences.iter().filter(|difference| difference.class == class).count()
    }

    /// [R106.22-2] The count of the indirect differences that name one of the entries as a
    /// possible cause.
    #[must_use]
    pub fn naming(&self, entries: &[&str]) -> usize {
        self.differences
            .iter()
            .filter(|difference| difference.class == CauseClass::Indirect && difference.causes.iter().any(|cause| entries.contains(&cause.as_str())))
            .count()
    }

    /// [R106.22-1] [R106.23-1] The lines of the step output: the line of the map check, the
    /// statements whose places go back to Semilla, then each difference that is not direct (a
    /// direct difference is a part of the judgment of its entry). A difference with no class is
    /// a mismatch: [`CompiledCauses::mismatch_lines`] shows it first in the review. With a limit,
    /// each class shows its first lines and a count.
    #[must_use]
    pub fn lines(&self, limit: bool, full: &str) -> Vec<String> {
        let mut out = vec![format!(
            "map check: {} compiled difference(s): {} direct{}, {} indirect, {} with no cause in the source; {} mismatch(es)",
            self.differences.len(),
            self.count(CauseClass::Direct),
            self.indirect_parts_text(),
            self.count(CauseClass::Indirect),
            self.count(CauseClass::Build),
            self.mismatches.len()
        )];
        out.extend(
            self.false_statements
                .iter()
                .map(|id| format!("  the statement {id} is false; Semilla describes its places (R106.23-2)")),
        );
        out.extend(
            [CauseClass::Indirect, CauseClass::Build]
                .into_iter()
                .flat_map(|class| self.class_lines(class, limit, full)),
        );
        out
    }

    /// [R111.9-2] The text after the count of the direct differences: the count of the direct
    /// differences with an entry of the class "indirect" and those entries (`(1 with an
    /// indirect part: f3)`), or nothing.
    fn indirect_parts_text(&self) -> String {
        let with: Vec<&CompiledDifference> = self
            .differences
            .iter()
            .filter(|difference| !difference.indirect_parts.is_empty())
            .collect();
        if with.is_empty() {
            return String::new();
        }
        let mut ids: Vec<&str> = with
            .iter()
            .flat_map(|difference| difference.indirect_parts.iter().map(String::as_str))
            .collect();
        ids.dedup();
        format!(" ({} with an indirect part: {})", with.len(), ids.join(", "))
    }

    /// [R106.23-1] The lines of the mismatches, the first lines of the review of the rest: each
    /// mismatch with its class and its cause, with no limit.
    #[must_use]
    pub fn mismatch_lines(&self) -> Vec<String> {
        if self.mismatches.is_empty() {
            return Vec::new();
        }
        let mut out = vec![format!(
            "the map check finds {} mismatch(es) (an alarm: the compiled diff does not match the map; the map is not complete, and the step is not rejected):",
            self.mismatches.len()
        )];
        out.extend(self.mismatches.iter().map(Mismatch::line));
        out
    }

    /// The lines of one class, each with an indent.
    fn class_lines(&self, class: CauseClass, limit: bool, full: &str) -> Vec<String> {
        let all: Vec<String> = self
            .differences
            .iter()
            .filter(|difference| difference.class == class)
            .map(|difference| format!("  {}", difference.line()))
            .collect();
        let shown = if limit { CLASS_LINES } else { all.len() };
        let more = all.len().saturating_sub(shown);
        let mut out: Vec<String> = all.into_iter().take(shown).collect();
        if more > 0 {
            out.push(format!("  … {more} more {} ({full})", class.words()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn difference(body: &str, class: CauseClass, causes: &[&str], by: &str) -> CompiledDifference {
        CompiledDifference {
            body: body.into(),
            place: "src/lib.rs:1".into(),
            class,
            causes: causes.iter().map(|cause| (*cause).to_string()).collect(),
            by: by.into(),
            ..CompiledDifference::default()
        }
    }

    #[test]
    fn a_direct_difference_with_an_indirect_entry_says_so_in_the_count_line() {
        let mut part = difference("shop::price", CauseClass::Direct, &["f1"], "");
        part.indirect_parts = vec!["f3".into()];
        let compiled = CompiledCauses {
            differences: vec![part, difference("shop::pick", CauseClass::Direct, &["f2"], "")],
            ..CompiledCauses::default()
        };
        assert_eq!(
            compiled.lines(true, "semilla expand --step 0")[0],
            "map check: 2 compiled difference(s): 2 direct (1 with an indirect part: f3), 0 indirect, 0 with no cause in the source; 0 mismatch(es)"
        );
        // Negative: with no indirect entry, the count line has no part text.
        let plain = CompiledCauses {
            differences: vec![difference("shop::pick", CauseClass::Direct, &["f2"], "")],
            ..CompiledCauses::default()
        };
        assert!(plain.lines(true, "x")[0].starts_with("map check: 1 compiled difference(s): 1 direct, 0 indirect"));
    }

    #[test]
    fn each_compiled_difference_shows_its_class_and_an_indirect_one_names_its_possible_causes() {
        let compiled = CompiledCauses {
            differences: vec![
                difference("shop::pick", CauseClass::Direct, &["f2"], ""),
                difference("shop::cost", CauseClass::Indirect, &["f1"], "the code of a changed macro definition"),
                difference(
                    "shop::add",
                    CauseClass::Build,
                    &["f3"],
                    "a manifest, a lock file, or a tool chain file changes",
                ),
            ],
            ..CompiledCauses::default()
        };
        let lines = compiled.lines(true, "semilla expand --step 0");
        assert_eq!(
            lines,
            [
                "map check: 3 compiled difference(s): 1 direct, 1 indirect, 1 with no cause in the source; 0 mismatch(es)",
                "  indirect: `shop::cost` (src/lib.rs:1): possible cause f1 (the code of a changed macro definition)",
                "  no cause in the source: `shop::add` (src/lib.rs:1): a manifest, a lock file, or a tool chain file changes (f3)",
            ]
        );
        assert_eq!(compiled.naming(&["f1"]), 1);
        // A direct difference is not an indirect difference that names its entry.
        assert_eq!(compiled.naming(&["f2"]), 0);
        assert_eq!(compiled.mismatch_lines(), Vec::<String>::new());
        // Negative: a difference with no class is a mismatch: the count line has it, and the
        // review shows its line first.
        let unknown = CompiledCauses {
            differences: vec![difference("shop::g", CauseClass::Unknown, &[], "")],
            mismatches: vec![Mismatch {
                part: 2,
                class: MismatchClass::WrongKind,
                text: "the entry f1 is \"syntax only\"".into(),
            }],
            false_statements: vec!["a1".into()],
            equal: Vec::new(),
            pairs: Vec::new(),
            definitions: std::collections::BTreeMap::new(),
            calls: Vec::new(),
        };
        let lines = unknown.lines(true, "semilla expand --step 0");
        assert!(lines[0].ends_with("0 with no cause in the source; 1 mismatch(es)"), "{lines:?}");
        assert_eq!(lines[1], "  the statement a1 is false; Semilla describes its places (R106.23-2)");
        assert_eq!(lines.len(), 2, "{lines:?}");
        let review = unknown.mismatch_lines();
        assert_eq!(
            review[1],
            "! map check mismatch (part 2, a line matched with a wrong kind): the entry f1 is \"syntax only\""
        );
    }
}
