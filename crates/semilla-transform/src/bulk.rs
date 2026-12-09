//! A checked replacement across data files beneath one directory.
#[derive(Clone, Debug)]
pub(crate) struct Selector {
    folder: String,
    suffix: String,
}

impl Selector {
    pub(crate) fn new(folder: String, suffix: String) -> Result<Self, String> {
        if folder.split('/').any(|part| matches!(part, "" | "." | "..")) || suffix.is_empty() || suffix.contains('/') {
            return Err("select a relative directory and a nonempty filename suffix".to_string());
        }
        Ok(Self {
            folder: folder + "/",
            suffix,
        })
    }

    pub(crate) fn paths<'a>(&self, paths: impl Iterator<Item = &'a String>) -> Vec<String> {
        paths
            .filter(|path| path.starts_with(&self.folder) && path.ends_with(&self.suffix))
            .cloned()
            .collect()
    }
}
