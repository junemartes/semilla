//! The headers of this computer that a project can include.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use semilla_tools::setup::Root;
use sha2::{Digest, Sha256};

pub(super) struct Headers {
    /// The headers that belong to the compiler, such as `stddef.h`.
    compiler: Option<PathBuf>,
}

impl Headers {
    /// The folders of the system, with the names that the facts give them. The first one has the
    /// standard library of C++.
    const SYSTEM: [(&str, &str); 2] = [("/usr/include", "/include"), ("/usr/local/include", "/local")];

    /// The headers for the server at `program`: `bin/clangd` and `lib/clang/23/include` are in one
    /// folder.
    pub(super) fn of(program: &Path) -> Headers {
        let versions = program.ancestors().nth(2).map(|home| home.join("lib/clang"));
        let versions = versions.and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten();
        let mut folders = versions.map(|version| version.path().join("include"));
        Headers {
            compiler: folders.find(|folder| folder.is_dir()),
        }
    }

    /// The folders with the names that the facts give them.
    pub(super) fn roots(self) -> Vec<Root> {
        let root = |folder, shown: &str| Root {
            folder,
            shown: shown.to_string(),
            grows: false,
        };
        let compiler = self.compiler.map(|folder| root(folder, "/clang"));
        let system = Headers::SYSTEM.map(|(folder, shown)| root(PathBuf::from(folder), shown));
        compiler
            .into_iter()
            .chain(system.into_iter().filter(|root| root.folder.is_dir()))
            .collect()
    }

    /// A text that changes with the headers of the system: with a path, a size, or a time.
    pub(super) fn digest() -> Result<String> {
        let mut digest = Sha256::new();
        let mut folders = Headers::SYSTEM.iter().map(|(folder, _)| Path::new(folder));
        folders
            .try_for_each(|folder| Headers::add(folder, &mut digest))
            .context("cannot read the headers of the system")?;
        let text = format!("{:x}", digest.finalize());
        Ok(format!("headers {}", &text[..16]))
    }

    /// True for a folder of the system.
    pub(super) fn has(folder: &Path) -> bool {
        Headers::SYSTEM.iter().any(|(system, _)| folder.starts_with(system))
    }

    /// Adds each file of a folder. A folder that is not there has none.
    pub(super) fn add(folder: &Path, digest: &mut Sha256) -> Result<()> {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|file| file.path())
            .collect();
        paths.sort();
        paths.iter().try_for_each(|path| {
            let data = std::fs::symlink_metadata(path)?;
            let time = data.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            digest.update(format!("{} {} {time}\n", path.display(), data.len()));
            if data.is_dir() { Headers::add(path, digest) } else { Ok(()) }
        })
    }
}
