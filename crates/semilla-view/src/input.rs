//! An intent review has exactly three inputs. Keep their contents alive for
//! the duration of the check and all projections of its verdict.

use std::path::Path;

use semilla_transform::{Files, Mapping, Verdict};

pub struct IntentSource {
    old: Files,
    new: Files,
    text: String,
}

impl IntentSource {
    /// # Errors
    /// An input could not be read. The message includes the path.
    pub fn load(old: &Path, new: &Path, intent: &Path) -> Result<Self, String> {
        let load = |path: &Path| Files::load(path).map_err(|error| format!("{}: {error}", path.display()));
        let (old, new) = (load(old)?, load(new)?);
        let text = std::fs::read_to_string(intent).map_err(|error| format!("{}: {error}", intent.display()))?;
        Ok(Self { old, new, text })
    }

    #[must_use]
    pub fn check(&self) -> Verdict<'_> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text: &self.text,
        }
        .check()
    }
}
