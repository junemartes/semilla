//! [R150-1] One place for the builds of the records (design 150).
//!
//! The compiled code can read the place of its build: `env!("CARGO_MANIFEST_DIR")`, `file!()`
//! in a file below the target folder, a path that a build script gives to the crate. So each
//! build of the records of one level and one configuration runs at one place of the cache
//! folder, `place/<name>`, for each folder set: the build folder is `<place>/build`, and the
//! target folder is `<place>/target`. Two builds of two trees then read the same place, also
//! when the two trees have different folder sets (design 28.9).
//!
//! The folders stay the folders of their set: before a build, a rename moves the build folder,
//! its file record, and the target folder of the set to the place; after the build, a rename
//! moves them back. A build reads and writes only the folders of its own set. The lock of the
//! place serves one build at a time, also across processes. The file `<place>/owner` names the
//! folders of the set while they are at the place, so a process that stops in a build leaves
//! the file, and the next process that takes the place moves the folders back first.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The file that names the folders of the set while they are at the place: one line for each
/// folder of [`Place::folders`], with the path of the folder of the set from the cache folder.
const OWNER: &str = "owner";

/// The place of one build. The drop moves the folders back to their set.
pub(crate) struct Place {
    /// The cache folder. The folders of each set are below it.
    cache: PathBuf,
    root: PathBuf,
    /// The lock of the place, for the time of the build.
    lock: std::fs::File,
}

impl Place {
    /// Takes the place of the builds with the name `name` (the level and the configuration) for
    /// the folders of one set below the cache folder: `build` (the build folder), and `target`
    /// (the target folder).
    ///
    /// # Errors
    /// Returns the cause when the lock or a move of a folder fails.
    pub(crate) fn take(cache: &Path, name: &str, build: &Path, target: &Path) -> Result<Place> {
        let base = cache.join("place");
        std::fs::create_dir_all(&base).with_context(|| format!("cannot create the folder {}", base.display()))?;
        let lock = std::fs::File::create(base.join(format!("{name}.lock")))?;
        lock.lock()?;
        let place = Place {
            cache: cache.to_path_buf(),
            root: base.join(name),
            lock,
        };
        place.give_back()?;
        std::fs::create_dir_all(&place.root)?;
        let sets = [build.to_path_buf(), build.with_extension("files"), target.to_path_buf()];
        let owner = sets
            .iter()
            .map(|path| path.strip_prefix(cache).ok().and_then(Path::to_str).map(|line| format!("{line}\n")))
            .collect::<Option<String>>()
            .with_context(|| format!("the folders of the build are not below the cache folder {}", cache.display()))?;
        std::fs::write(place.root.join(OWNER), owner)?;
        sets.iter()
            .zip(place.folders())
            .try_for_each(|(from, to)| Place::move_folder(from, &to))?;
        Ok(place)
    }

    /// The build folder at the place.
    pub(crate) fn build(&self) -> PathBuf {
        self.root.join("build")
    }

    /// The target folder at the place.
    pub(crate) fn target(&self) -> PathBuf {
        self.root.join("target")
    }

    /// Moves the folders back to their set, and gives the place to the next build.
    ///
    /// # Errors
    /// Returns the cause when a move fails. The owner file then stays for the next build.
    pub(crate) fn end(self) -> Result<()> {
        self.give_back()
    }

    /// The folders at the place: the build folder, its file record (the name of
    /// [`semilla_repo::git::Repo::checkout_build`]), and the target folder.
    fn folders(&self) -> [PathBuf; 3] {
        [self.build(), self.build().with_extension("files"), self.target()]
    }

    /// Moves a folder or a file if it exists. A folder set that has no build yet has no folder.
    fn move_folder(from: &Path, to: &Path) -> Result<()> {
        if from.symlink_metadata().is_err() {
            return Ok(());
        }
        to.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        std::fs::rename(from, to).with_context(|| format!("cannot move {} to {}", from.display(), to.display()))
    }

    /// Moves each folder at the place back to the set that the owner file names, then removes
    /// the place. A place with no owner file has no folder of a set.
    fn give_back(&self) -> Result<()> {
        let owner = match std::fs::read_to_string(self.root.join(OWNER)) {
            Ok(owner) => owner,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.into()),
        };
        let sets = owner.lines().map(|line| self.cache.join(line));
        self.folders()
            .into_iter()
            .zip(sets)
            .try_for_each(|(from, to)| Place::move_folder(&from, &to))?;
        match std::fs::remove_dir_all(&self.root) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }
}

impl Drop for Place {
    /// A failed move leaves the owner file: the next process that takes the place moves the
    /// folders back. The lock ends after the moves.
    fn drop(&mut self) {
        let _ = self.give_back();
        let _ = self.lock.unlock();
    }
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
