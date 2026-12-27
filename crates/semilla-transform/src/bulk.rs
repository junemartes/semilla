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

    pub(crate) fn selected(text: &str, old: &crate::Files, lang: semilla_syntax::lang::Lang) -> std::collections::BTreeSet<String> {
        let entries = crate::intent::Parser::parse(text, lang);
        let mut statements = Vec::new();
        crate::intent::Entry::stmts(&entries, &mut statements);
        statements
            .into_iter()
            .filter_map(|stmt| match &stmt.op {
                crate::intent::Op::BulkText { selector, .. } => Some(selector.paths(old.texts.keys())),
                _ => None,
            })
            .flatten()
            .collect()
    }

    pub(crate) fn destinations<'a>(
        &self,
        paths: impl Iterator<Item = &'a String>,
        renames: &std::collections::BTreeMap<String, String>,
    ) -> Vec<String> {
        self.paths(paths)
            .into_iter()
            .map(|path| renames.get(&path).cloned().unwrap_or(path))
            .collect()
    }

    pub(crate) fn paths<'a>(&self, paths: impl Iterator<Item = &'a String>) -> Vec<String> {
        paths
            .filter(|path| path.starts_with(&self.folder) && path.ends_with(&self.suffix))
            .cloned()
            .collect()
    }
}
