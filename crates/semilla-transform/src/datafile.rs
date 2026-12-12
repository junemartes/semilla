//! Checked replacements in UTF-8 data files.

use std::ops::Range;

use toml_edit::{ImDocument, Key};

use crate::check::FileDiff;
use crate::dataedit::Selection;
use crate::eval::{Done, Eval};
use crate::intent::Literal;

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

pub(crate) struct DataFile<'a> {
    path: &'a str,
    old: &'a str,
    new: &'a str,
}

impl DataFile<'_> {
    fn value_span(source: &str, path: &[Key]) -> Option<Range<usize>> {
        let doc = ImDocument::parse(source).ok()?;
        path.iter().try_fold(doc.as_item(), |item, key| item.get(key.get()))?.as_value()?.span()
    }

    fn is_toml(&self) -> bool {
        std::path::Path::new(self.path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
    }

    /// A named value suffices only when the text on both sides of it stays equal.
    pub(crate) fn single_key(path: &str, old: &str, new: &str) -> Option<String> {
        let data = DataFile { path, old, new };
        if !data.is_toml() {
            return None;
        }
        let doc = ImDocument::parse(old).ok()?;
        let at = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        let name = Self::at_value(doc.as_item(), at)?;
        let Selection::Pair { old: a, new: b } = data.key(&name, KeyAction::Change).ok()? else {
            return None;
        };
        (old[..a.start] == new[..b.start] && old[a.end..] == new[b.end..]).then_some(name)
    }

    fn at_value(item: &toml_edit::Item, at: usize) -> Option<String> {
        item.as_table_like()?.iter().find_map(|(name, child)| {
            let key = if !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')) {
                name.to_string()
            } else {
                format!("{name:?}")
            };
            if child.is_table_like() {
                return Some(format!("{key}.{}", Self::at_value(child, at)?));
            }
            let range = child.as_value()?.span()?;
            (range.start <= at && at <= range.end).then_some(key)
        })
    }

    fn key(&self, key: &str, action: KeyAction) -> Result<Selection, String> {
        if !self.is_toml() {
            return Err(format!("a TOML key needs a .toml file at {}", self.path));
        }
        let path = Key::parse(key).map_err(|error| format!("invalid TOML key {key}: {error}"))?;
        if !matches!(action, KeyAction::Change) {
            return self.membership(&path, action);
        }
        let (Some(old), Some(new)) = (Self::value_span(self.old, &path), Self::value_span(self.new, &path)) else {
            return Err(format!("both TOML documents must contain a value for {key} in {}", self.path));
        };
        Ok(Selection::Pair { old, new })
    }
    fn membership(&self, path: &[Key], action: KeyAction) -> Result<Selection, String> {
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
        let span = Self::isolated(large, small, start..end, parents).unwrap_or_else(|| Self::assignment(large, start..end, parents));
        match action {
            KeyAction::Add => Ok(Selection::Insert(span)),
            KeyAction::Remove => Ok(Selection::Replace(span, String::new())),
            KeyAction::Change => unreachable!(),
        }
    }

    /// An isolated key can also own surrounding blank lines or the newline
    /// before a final assignment in a file without a trailing newline.
    fn isolated(large: &str, small: &str, span: Range<usize>, parents: &[Key]) -> Option<Range<usize>> {
        let Range { start, end } = span;
        let bytes = large.len().checked_sub(small.len())?;
        let prefix = large.bytes().zip(small.bytes()).take_while(|(a, b)| a == b).count();
        let suffix = large.bytes().rev().zip(small.bytes().rev()).take_while(|(a, b)| a == b).count();
        // The extra bytes must contain this assignment, its separators and optional end-of-line comment.
        let first = end.saturating_sub(bytes).max(small.len() - suffix);
        (first..=start.min(prefix))
            .find(|at| {
                let Some(before) = large.get(*at..start) else { return false };
                let Some(after) = large.get(end..(*at + bytes)) else { return false };
                let before = before.trim().trim_start_matches(',').trim();
                let dotted = before.strip_suffix('.').and_then(|prefix| Key::parse(prefix).ok());
                let named = dotted.is_some_and(|parts| parents.ends_with(&parts));
                let tail = after.trim_start_matches([' ', '\t']).trim_start_matches(',').trim_end();
                (before.is_empty() || named) && (tail.is_empty() || tail.starts_with('#') && !tail.contains(['\n', '\r']))
            })
            .map(|at| at..at + bytes)
    }

    /// A standalone assignment owns its indentation and line ending. An inline
    /// entry owns one comma, and a dotted assignment includes its parent path.
    fn assignment(text: &str, span: Range<usize>, parents: &[Key]) -> Range<usize> {
        let start = text[..span.start].rfind('\n').map_or(0, |i| i + 1);
        let prefix = &text[start..span.start];
        let tail = &text[span.end..];
        let after = tail.trim_start_matches([' ', '\t']);
        let dotted = prefix.trim().strip_suffix('.').and_then(|path| Key::parse(path).ok());
        if prefix.trim().is_empty() || dotted.is_some_and(|path| parents.ends_with(&path)) {
            let end = tail.find('\n').map_or(text.len(), |i| span.end + i + 1);
            return start..end;
        }
        if let Some(rest) = after.strip_prefix(',') {
            return span.start..text.len() - rest.trim_start_matches([' ', '\t']).len();
        }
        let before = text[..span.start].trim_end_matches([' ', '\t']);
        before.strip_suffix(',').map_or(span.start, str::len)..span.end
    }
}

impl<'a> Eval<'a> {
    pub(crate) fn data_file(&self, path: &str) -> Result<&'a (String, String), String> {
        if FileDiff::is_rust(path) {
            return Err(format!("\"{path}\" is a Rust file: its statements explain its tree"));
        }
        let from = crate::datalines::DataView::old_path(&self.trees.renames, path);
        self.trees
            .data
            .get(path)
            .filter(|_| self.trees.old_files.contains(from))
            .ok_or_else(|| format!("both trees must contain UTF-8 text at {path}"))
    }

    pub(crate) fn file_text(&mut self, id: usize, path: &str, edits: &[Literal]) -> Result<Done, String> {
        let source = self.data_file(path)?;
        let transfers = edits.iter().filter_map(|edit| Some((edit.destination()?, &edit.from)));
        let moves = transfers
            .map(|(to, text)| {
                if to == path || FileDiff::is_rust(to) {
                    return Err("move needs a different non-Rust destination".to_string());
                }
                let dest = self.trees.data.get(to).ok_or_else(|| format!("move needs a UTF-8 destination at {to}"))?;
                if source.1.contains(text) || dest.0.contains(text) {
                    return Err(format!("moved text must leave {path} and be new to {to}"));
                }
                let at = Literal::unique(&dest.1, text).ok_or_else(|| format!("moved text must occur once in {to}"))?;
                let old = crate::datalines::DataView::old_path(&self.trees.renames, to);
                // The unique match bounds the entire range in the destination.
                Ok((to, at..at + text.len(), self.trees.old_files.contains(old).then_some(dest)))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut done = self.literals(id, &[path.to_owned()], edits)?;
        done.1.extend(moves.into_iter().flat_map(|(to, range, data)| {
            if let Some(dest) = data {
                self.data_edits.select(id, to, vec![Selection::Insert(range)], dest).1
            } else {
                self.data_edits.incoming(id, to, range);
                Vec::new()
            }
        }));
        Ok(done)
    }

    pub(crate) fn toml_key(&mut self, id: usize, path: &str, key: &str, action: KeyAction) -> Result<Done, String> {
        let data = self.data_file(path)?;
        let edit = DataFile {
            path,
            old: &data.0,
            new: &data.1,
        }
        .key(key, action)?;
        Ok(self.data_edits.select(id, path, vec![edit], data))
    }

    pub(crate) fn bulk_text(&mut self, id: usize, selector: &crate::bulk::Selector, edit: &Literal) -> Result<Done, String> {
        let paths = selector.destinations(self.trees.old_files.iter(), &self.trees.renames);
        if paths.is_empty() {
            return Err("the file selector matched no old files".to_string());
        }
        self.literals(id, &paths, std::slice::from_ref(edit))
    }

    fn literals(&mut self, id: usize, paths: &[String], edits: &[Literal]) -> Result<Done, String> {
        let selections = paths
            .iter()
            .map(|path| {
                let data = self.data_file(path)?;
                let edit = edits.iter().map(|literal| literal.select(path, &data.0)).collect::<Result<_, _>>()?;
                Ok((path, data, edit))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let lines = selections
            .into_iter()
            .flat_map(|(path, data, edit)| self.data_edits.select(id, path, edit, data).1)
            .collect();
        Ok((Vec::new(), lines))
    }
}
