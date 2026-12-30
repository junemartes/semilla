use crate::recstore::{FileStore, RecordStore};
use anyhow::Result;
use std::path::Path;

pub(super) struct RecordCopy<'a> {
    pub(super) store: &'a FileStore,
    pub(super) cache: &'a Path,
    pub(super) records: &'a Path,
}

impl RecordCopy<'_> {
    pub(super) fn copy(&self, files: &[String]) -> Result<()> {
        files.iter().try_for_each(|file| self.copy_unit(file))
    }

    fn copy_unit(&self, file: &str) -> Result<()> {
        let Self { store, cache, records } = *self;
        store.put_file(cache, file, &records.join(file))?;
        // The index of a unit task is the index of the copy.
        crate::recstore::index_for_copy(&records.join(file), &cache.join(file));
        // The front end record of the unit goes with its record file. A unit
        // whose driver wrote no front end record has none: pass A then has no names of the
        // compiler for the tree.
        let front = semilla_normal::front_file(file);
        // The two files of the macro record go with it too, by content.
        let index = semilla_normal::macros_file(file);
        let code = index.replace(".macros.json", ".macros.nodes");
        // The doc test record of a library goes with it too.
        [front, index, code, semilla_normal::doctests_file(file)]
            .iter()
            .filter(|name| records.join(name).is_file())
            .try_for_each(|name| store.put_file(cache, name, &records.join(name)))?;
        Ok(())
    }
}
