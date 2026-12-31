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
    pub places: Vec<crate::places::Lines>,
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
    pub lines: Vec<crate::places::Lines>,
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

/// [R106.23-1] One mismatch of the map check: the part of the check (1: outside the map, 2:
/// inside an entry, 3: the pairing, 4: one answer for one place), the class, and the text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mismatch {
    pub part: u8,
    pub class: MismatchClass,
    pub text: String,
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
    pub places: Vec<crate::places::Lines>,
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
    pub places: Vec<crate::places::Lines>,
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
    pub places: Vec<crate::places::Lines>,
    /// The proof: `equal MIR text`, or the result of the equivalence check.
    pub proof: String,
}
