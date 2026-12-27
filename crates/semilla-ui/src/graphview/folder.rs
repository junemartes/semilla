//! The graph view as a folder of files, for a server that has many reviews.

use std::path::Path;

use super::PackedGraph;
use crate::assets::{GRAPH_ASSETS, GRAPH_PAGE};

impl PackedGraph {
    /// Writes the page, its scripts, and its data into a new folder. Each data file is a gzip
    /// file with the ending `.gz`; the state is plain text.
    ///
    /// # Errors
    /// The folder exists, or a file cannot be written.
    pub fn write_folder(&self, root: &Path) -> std::io::Result<()> {
        std::fs::create_dir(root)?;
        std::iter::once(&GRAPH_PAGE)
            .chain(GRAPH_ASSETS)
            .try_for_each(|asset| std::fs::write(root.join(asset.name), asset.text))?;
        let data = root.join("graph").join(self.state.data.name());
        self.files.iter().try_for_each(|(name, bytes)| {
            let file = data.join(format!("{name}.gz"));
            file.parent().map_or(Ok(()), std::fs::create_dir_all)?;
            std::fs::write(file, bytes)
        })?;
        std::fs::write(root.join("graph/state.json"), serde_json::to_string(&self.state)?)
    }
}
