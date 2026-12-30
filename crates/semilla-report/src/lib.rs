//! The parts of the result of a check that need no compiled code: the line diff of a step
//! ([`linediff`]), the organization checks ([`organize`]), the text of a report and the net map
//! ([`views`]), and the result words of the text ([`words`]). The program uses them for each
//! language. Three plain types of a command are here too, because the program and the verifier
//! name them: the options of a check ([`Options`]), the sides of `semilla expand` ([`Sides`]), and
//! a `cfg` attribute that hides changed code from the build check ([`TargetHidden`]). The crate
//! depends on no crate that reads the records of a compiler.

pub mod linediff;
pub mod organize;
pub mod views;
pub mod words;

/// The options of a change set check.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Require groups (the final check before a review). Without it, missing groups are a warning.
    pub require_groups: bool,
    /// Derive a fact for each edit with no claim (design 24.2).
    pub derive_edits: bool,
    /// [R146-1] True when the head tree differs from the tree of the last step only in its
    /// formatting: the check of the library accepts the empty mapping from the one tree to the
    /// other. The caller runs that check, as for each tree of a session.
    pub head_formatting_only: bool,
}

/// The sides that `semilla expand` prints (R63.5-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    Both,
    Before,
    After,
}

/// R68.12-1: one `cfg` attribute of the new tree whose condition the target of the build check
/// makes false, around changed code: the check did not build that code.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TargetHidden {
    pub file: String,
    /// The line of the attribute.
    pub line: usize,
    /// The text of the attribute: `#[cfg(not(target_feature = "sse2"))]`.
    pub attr: String,
    /// The changed lines of the new tree in the range of the attribute.
    pub changed: Vec<usize>,
}

impl TargetHidden {
    /// The line of the step output.
    #[must_use]
    pub fn text(&self, target: &str) -> String {
        let lines: Vec<String> = self.changed.iter().map(|line| format!("{}:{line}", self.file)).collect();
        format!(
            "! build check: not built: the check did not build the changed code under `{}` at {}:{} (changed lines: {}): the target of the check ({target}) makes the condition false",
            self.attr,
            self.file,
            self.line,
            lines.join(", ")
        )
    }
}

#[cfg(test)]
mod tests {
    use semilla_syntax::Workspace;

    const MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n";

    /// A workspace with one crate `demo` whose `src/lib.rs` has the text `src`.
    pub(crate) fn load(src: &str) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), MANIFEST).unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), src).unwrap();
        let ws = Workspace::load_for_tests(dir.path()).unwrap();
        // Design 52.1: each source text of the tests has the parts of each node.
        for item in ws.items.values() {
            assert_eq!(item.body.as_ref().and_then(|body| body.parts_fault(&mut 0)), None, "{}", item.path);
        }
        (dir, ws)
    }
}
