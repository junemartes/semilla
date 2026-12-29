//! The compiler of TypeScript.

use std::path::{Path, PathBuf};

use crate::wanted::Wanted;

/// How Semilla finds the compiler of TypeScript.
pub const TSC: Wanted = Wanted {
    name: "tsc",
    setting: "SEMILLA_TSC",
    install: "Install the package `typescript`",
};

/// The package of the compiler.
pub struct Package;

impl Package {
    /// The program of this computer in the package whose script is at `path`. The package has one
    /// since version 7. The sandbox lets no program start the script engine for the script.
    #[must_use]
    pub fn native(path: &Path) -> Option<PathBuf> {
        let script = std::fs::canonicalize(path).ok()?;
        let packages = script
            .ancestors()
            .find(|folder| folder.file_name().is_some_and(|name| name == "node_modules"))?;
        let system = match std::env::consts::OS {
            "macos" => "darwin",
            "windows" => "win32",
            other => other,
        };
        let machine = if std::env::consts::ARCH == "aarch64" { "arm64" } else { "x64" };
        let program = packages.join(format!("@typescript/typescript-{system}-{machine}/lib/tsc"));
        std::fs::canonicalize(program).ok()
    }
}
