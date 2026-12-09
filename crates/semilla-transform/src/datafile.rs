//! Checked replacements in UTF-8 data files.

use std::ops::Range;

use toml_edit::{ImDocument, Key};

use crate::check::FileDiff;
use crate::eval::{Done, Eval, FileOp};

struct DataFile<'a> {
    path: &'a str,
    old: &'a str,
    new: &'a str,
}

impl DataFile<'_> {
    /// A substitution accounts for every byte in the new file.
    fn replace(&self, range: Range<usize>, value: &str) -> Result<(FileOp, Done), String> {
        let line = self.old[..range.start].split('\n').count();
        let mut text = self.old.to_owned();
        text.replace_range(range, value);
        if self.old == self.new || text != self.new {
            return Err(format!("the replacement does not explain the change to {}", self.path));
        }
        Ok((
            FileOp::Write(self.path.to_owned(), text),
            (Vec::new(), vec![(self.path.to_owned(), line)]),
        ))
    }

    fn literal(&self, from: &str, to: &str) -> Result<(FileOp, Done), String> {
        let (start, _) = self
            .old
            .match_indices(from)
            .next()
            .filter(|(start, _)| !from.is_empty() && self.old.rfind(from) == Some(*start))
            .ok_or_else(|| format!("the old text must occur once in {}", self.path))?;
        self.replace(start..start + from.len(), to)
    }

    fn value_span(source: &str, path: &[Key]) -> Option<Range<usize>> {
        let doc = ImDocument::parse(source).ok()?;
        path.iter().try_fold(doc.as_item(), |item, key| item.get(key.get()))?.as_value()?.span()
    }

    fn key(&self, key: &str) -> Result<(FileOp, Done), String> {
        if !std::path::Path::new(self.path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            return Err(format!("a TOML key needs a .toml file at {}", self.path));
        }
        let path = Key::parse(key).map_err(|error| format!("invalid TOML key {key}: {error}"))?;
        let (Some(old), Some(new)) = (Self::value_span(self.old, &path), Self::value_span(self.new, &path)) else {
            return Err(format!("both TOML documents must contain a value for {key} in {}", self.path));
        };
        self.replace(old, &self.new[new])
    }
}

impl Eval<'_> {
    fn data_file<'a>(&'a self, path: &'a str) -> Result<DataFile<'a>, String> {
        if FileDiff::is_rust(path) {
            return Err(format!("\"{path}\" is a Rust file: its statements explain its tree"));
        }
        let (old, new) = self
            .trees
            .data
            .get(path)
            .ok_or_else(|| format!("both trees must contain UTF-8 text at {path}"))?;
        Ok(DataFile { path, old, new })
    }

    pub(crate) fn file_text(&mut self, path: &str, from: &str, to: &str) -> Result<Done, String> {
        let (op, done) = self.data_file(path)?.literal(from, to)?;
        self.file_ops.push(op);
        Ok(done)
    }

    pub(crate) fn toml_key(&mut self, path: &str, key: &str) -> Result<Done, String> {
        let (op, done) = self.data_file(path)?.key(key)?;
        self.file_ops.push(op);
        Ok(done)
    }
}
