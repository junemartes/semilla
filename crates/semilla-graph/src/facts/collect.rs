//! The order of the work.

use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use super::library::Reader;
use super::program::{Launch, Workplace};
use super::scip::Index;
use super::server::{Indexer, Limits, Server};
use super::sources::Questions;
use super::trees::{MANIFEST, Tree};
use super::{FactKey, Facts, Program};

/// The input of the facts of one pair of trees.
#[derive(Clone, Debug)]
pub struct FactSource {
    pub program: Program,
    /// The folder with the old tree, and the folder with the new tree. The collector copies the
    /// trees and never changes them.
    pub old: PathBuf,
    pub new: PathBuf,
    /// The path of each file of the old tree that has a removed line. Only these files get
    /// [`Facts::old_values`] and [`Facts::old_files`]. They get no fact when the old tree has no
    /// `Cargo.toml` at its root.
    pub old_files: BTreeSet<String>,
    /// True when the build scripts and the procedural macros of the project can run. They run
    /// only in the full sandbox.
    pub project_code: bool,
    /// A folder for the work. The built macros stay there, so the next run is faster. Two runs at
    /// the same time need two folders.
    pub work: PathBuf,
}

impl FactSource {
    /// The identity of the result.
    ///
    /// # Errors
    /// Returns an error when a file of a tree cannot be read.
    pub fn key(&self) -> Result<FactKey> {
        let mut digest = Sha256::new();
        digest.update(Tree::read(&self.old)?.digest()?);
        digest.update(Tree::read(&self.new)?.digest()?);
        self.old_files.iter().for_each(|file| digest.update(Sha256::digest(file)));
        Ok(FactKey {
            trees: format!("{:x}", digest.finalize()),
            analyzer: self.program.version.clone(),
            project_code: Launch::no_code(self.project_code).is_none(),
        })
    }

    /// Asks rust-analyzer for the facts. `progress` gets one line for each part of the work. No
    /// process of rust-analyzer stays after this method.
    ///
    /// # Errors
    /// Returns an error when the new tree has no `Cargo.toml` at its root, and when a file cannot
    /// be read or written. Returns an error when rust-analyzer does not start, ends, or gives no
    /// answer in the time limit.
    pub fn collect(&self, progress: impl Fn(&str)) -> Result<Facts> {
        self.collect_within(Limits::DEFAULT, progress)
    }

    pub(super) fn collect_within(&self, limits: Limits, progress: impl Fn(&str)) -> Result<Facts> {
        let (old, new) = (Tree::read(&self.old)?, Tree::read(&self.new)?);
        if !new.has(MANIFEST) {
            bail!("the tree has no {MANIFEST}");
        }
        let old_files = old.rust_files().into_iter().filter(|path| self.old_files.contains(path));
        let old_files: Vec<String> = old_files.filter(|_| old.has(MANIFEST)).collect();
        let launch = self.launch(&old, &new, !old_files.is_empty())?;
        let place = &launch.place;
        let mut folders = vec![&place.new];
        folders.extend((!old_files.is_empty()).then_some(&place.old));

        progress("rust-analyzer loads the project");
        let mut indexer = Indexer::start(&launch, &place.new)?;
        let old_indexer = (!old_files.is_empty()).then(|| Indexer::start(&launch, &place.old));
        let old_indexer = old_indexer.transpose()?;
        let mut server = Server::start(&launch, &folders, limits)?;
        let problem = server.load()?;

        progress("rust-analyzer gives the types of the values");
        let old_values = server.values(&place.old, &old_files)?;
        let mut new_values = server.values(&place.new, &new.rust_files())?;

        progress("rust-analyzer writes the index");
        let mut index = Index::read(indexer.finish()?)?;
        // A change can repair a tree that did not load, so a missing old index is no error.
        let old_index = old_indexer.map(|mut indexer| Index::read(indexer.finish()?)).transpose();
        let problem = problem.or_else(|| old_index.is_err().then(|| "it made no index of the old tree".to_string()));
        new_values.retain(|path, _| index.files.contains_key(path));

        progress("rust-analyzer gives the definitions");
        let old = old_index
            .ok()
            .flatten()
            .map(|old| index.add_old(old, &old_files, Questions::new(&mut server, &place.old)));
        let mut old = old.transpose()?.unwrap_or_default();
        let mut questions = Questions::new(&mut server, &place.new);
        questions.add_types(&mut index.files)?;
        let known = index.definitions();
        old.by_place.extend(questions.add_definitions(&mut index, &known)?);
        let reader = Reader::new(questions, &mut index.symbols, old.by_place);
        let locals = index.files.values().flat_map(|file| file.locals.values());
        let types = locals.flat_map(|local| &local.types).map(|home| home.place.clone()).collect();
        let library = reader.read(types).context("cannot read the libraries")?;
        Ok(Facts {
            symbols: index.symbols,
            files: index.files,
            library,
            new_values,
            old_values,
            old_files: old.files,
            limit: launch.limit(problem),
        })
    }

    /// Makes the work folder with the copies of the trees.
    fn launch(&self, old: &Tree, new: &Tree, with_old: bool) -> Result<Launch<'_>> {
        let no_code = Launch::no_code(self.project_code);
        let place = Workplace::create(&self.work)?;
        Workplace::copy(new, &place.new, no_code.is_none())?;
        if with_old {
            Workplace::copy(old, &place.old, no_code.is_none())?;
        }
        Ok(Launch {
            program: &self.program,
            place,
            no_code,
        })
    }
}
