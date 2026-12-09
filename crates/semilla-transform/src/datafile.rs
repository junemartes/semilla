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

    fn key(&self, key: &str, action: KeyAction) -> Result<(FileOp, Done), String> {
        if !std::path::Path::new(self.path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            return Err(format!("a TOML key needs a .toml file at {}", self.path));
        }
        let path = Key::parse(key).map_err(|error| format!("invalid TOML key {key}: {error}"))?;
        if !matches!(action, KeyAction::Change) {
            return self.membership(&path, action);
        }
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

    pub(crate) fn toml_key(&mut self, path: &str, key: &str, action: KeyAction) -> Result<Done, String> {
        let (op, done) = self.data_file(path)?.key(key, action)?;
        self.file_ops.push(op);
        Ok(done)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum KeyAction {
    Change,
    Add,
    Remove,
}

impl KeyAction {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "changed" => Some(Self::Change),
            "added" => Some(Self::Add),
            "removed" => Some(Self::Remove),
            _ => None,
        }
    }
}

impl DataFile<'_> {
    fn membership(&self, path: &[Key], action: KeyAction) -> Result<(FileOp, Done), String> {
        let (large, small) = match action {
            KeyAction::Add => (self.new, self.old),
            KeyAction::Remove => (self.old, self.new),
            KeyAction::Change => unreachable!(),
        };
        let doc = ImDocument::parse(large).map_err(|error| error.to_string())?;
        let smaller = ImDocument::parse(small).map_err(|error| error.to_string())?;
        let (key, parents) = path.split_last().ok_or("expected a TOML key")?;
        if path.iter().try_fold(smaller.as_item(), |item, part| item.get(part.get())).is_some() {
            return Err("the smaller document already contains the TOML key".to_string());
        }
        let (name, value) = parents
            .iter()
            .try_fold(doc.as_item(), |item, part| item.get(part.get()))
            .and_then(toml_edit::Item::as_table_like)
            .and_then(|table| table.get_key_value(key.get()))
            .ok_or("the selected TOML key is missing")?;
        let start = name.span().ok_or("missing TOML key span")?.start;
        let end = value
            .as_value()
            .and_then(toml_edit::Value::span)
            .ok_or("the TOML key must hold a value")?
            .end;
        let bytes = large
            .len()
            .checked_sub(small.len())
            .ok_or("the key does not explain the size difference")?;
        let prefix = large.bytes().zip(small.bytes()).take_while(|(a, b)| a == b).count();
        let suffix = large.bytes().rev().zip(small.bytes().rev()).take_while(|(a, b)| a == b).count();
        // The extra bytes must contain this assignment, its separators and optional end-of-line comment.
        let first = end.saturating_sub(bytes).max(small.len() - suffix);
        let at = (first..=start.min(prefix))
            .find(|at| {
                let Some(before) = large.get(*at..start) else { return false };
                let Some(after) = large.get(end..(*at + bytes)) else { return false };
                let before = before.trim().trim_start_matches(',').trim();
                let dotted = before.strip_suffix('.').and_then(|prefix| Key::parse(prefix).ok());
                let named = dotted.is_some_and(|parts| parents.ends_with(&parts));
                let tail = after.trim().trim_start_matches(',').trim();
                (before.is_empty() || named) && (tail.is_empty() || tail.starts_with('#') && !tail.contains(['\n', '\r']))
            })
            .ok_or_else(|| format!("the selected key does not explain the change to {}", self.path))?;
        match action {
            KeyAction::Add => self.replace(at..at, &large[at..at + bytes]),
            KeyAction::Remove => self.replace(at..at + bytes, ""),
            KeyAction::Change => unreachable!(),
        }
    }
}

impl Eval<'_> {
    pub(crate) fn bulk_text(&mut self, selector: &crate::bulk::Selector, from: &str, to: &str) -> Result<Done, String> {
        let paths = selector.paths(self.trees.old_files.iter());
        if paths.is_empty() {
            return Err("the file selector matched no old files".to_string());
        }
        let writes = paths
            .iter()
            .map(|path| self.data_file(path)?.literal(from, to))
            .collect::<Result<Vec<_>, _>>()?;
        let lines = writes
            .into_iter()
            .flat_map(|(op, (_, lines))| {
                self.file_ops.push(op);
                lines
            })
            .collect();
        Ok((Vec::new(), lines))
    }
}
