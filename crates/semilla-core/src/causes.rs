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

/// The compiled differences of a step with their causes (R106.22-1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledCauses {
    pub differences: Vec<CompiledDifference>,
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

    /// [R106.22-1] The lines of the step output: the counts, then each difference that is not
    /// direct (a direct difference is a part of the judgment of its entry). With a limit, each
    /// class shows its first lines and a count.
    #[must_use]
    pub fn lines(&self, limit: bool, full: &str) -> Vec<String> {
        let unknown = self.count(CauseClass::Unknown);
        let tail = if unknown == 0 {
            String::new()
        } else {
            format!(", {unknown} with no class")
        };
        let mut out = vec![format!(
            "compiled differences: {}: {} direct, {} indirect, {} with no cause in the source{tail}",
            self.differences.len(),
            self.count(CauseClass::Direct),
            self.count(CauseClass::Indirect),
            self.count(CauseClass::Build)
        )];
        out.extend(
            [CauseClass::Unknown, CauseClass::Indirect, CauseClass::Build]
                .into_iter()
                .flat_map(|class| self.class_lines(class, limit, full)),
        );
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
        }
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
        };
        let lines = compiled.lines(true, "semilla expand --step 0");
        assert_eq!(
            lines,
            [
                "compiled differences: 3: 1 direct, 1 indirect, 1 with no cause in the source",
                "  indirect: `shop::cost` (src/lib.rs:1): possible cause f1 (the code of a changed macro definition)",
                "  no cause in the source: `shop::add` (src/lib.rs:1): a manifest, a lock file, or a tool chain file changes (f3)",
            ]
        );
        assert_eq!(compiled.naming(&["f1"]), 1);
        // A direct difference is not an indirect difference that names its entry.
        assert_eq!(compiled.naming(&["f2"]), 0);
        // Negative: a difference with no class shows in the count line and in its own line.
        let unknown = CompiledCauses {
            differences: vec![difference("shop::g", CauseClass::Unknown, &[], "")],
        };
        let lines = unknown.lines(true, "semilla expand --step 0");
        assert!(lines[0].ends_with(", 1 with no class"), "{lines:?}");
        assert!(lines[1].starts_with("  no class: `shop::g`"), "{lines:?}");
    }
}
