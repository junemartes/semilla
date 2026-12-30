//! The write of a full record file from a record file with keys: the place of the keys line,
//! and the pointer lines that get their stored records.

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use semilla_repo::db::{Db, Kind};

use super::{BODY_FORMAT, BODY_PHASE, MissingBody, POINTER_MEMBER};

/// The start of the last line of a file and the count of its lines.
pub(super) fn last_line_start(file: &Path) -> Result<(u64, usize)> {
    use std::io::BufRead as _;
    let mut last_seen = 0u64;
    let mut count = 0usize;
    let mut reader = std::io::BufReader::new(std::fs::File::open(file)?);
    let mut line = Vec::new();
    let mut at = 0u64;
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line)?;
        if read == 0 {
            break;
        }
        last_seen = at;
        at += read as u64;
        count += 1;
    }
    Ok((last_seen, count))
}

/// The text of a file from the byte `at` to its end.
pub(super) fn read_from(file: &Path, at: u64) -> Result<String> {
    use std::io::{Read as _, Seek as _};
    let mut handle = std::fs::File::open(file)?;
    handle.seek(std::io::SeekFrom::Start(at))?;
    let mut text = String::new();
    handle.read_to_string(&mut text)?;
    Ok(text)
}

/// The result of the write of a full record file: the new records with a key (for the store)
/// and the counts of the timing lines.
#[derive(Default)]
pub(super) struct Resolved {
    /// [R99.8-1] The new records with a key, for the store.
    pub(super) fresh: Vec<(String, String)>,
    pub(super) from_store: u64,
    pub(super) new: u64,
    pub(super) written: u64,
    pub(super) moved: u64,
}

/// Writes the full record file of `file` (all lines but the keys line) to `temporary`: a pointer
/// line gets its stored record, and each other line stays. A pointer with no stored record
/// removes `temporary` and gives [`MissingBody`].
pub(super) fn write_resolved(
    db: &Arc<Db>,
    file: &Path,
    temporary: &Path,
    list: &[Option<String>],
    table: &semilla_normal::anchors::Table,
    count: usize,
) -> Result<Resolved> {
    use std::io::{BufRead as _, Write as _};
    let mut out = std::io::BufWriter::new(std::fs::File::create(temporary)?);
    let mut reader = std::io::BufReader::new(std::fs::File::open(file)?);
    let mut resolved = Resolved::default();
    let mut line = String::new();
    for at in 0..count - 1 {
        line.clear();
        reader.read_line(&mut line)?;
        let text = line.trim_end_matches('\n');
        let key = at.checked_sub(1).and_then(|at| list[at].clone());
        let pointer = text
            .starts_with(&format!("{{\"{POINTER_MEMBER}\""))
            .then(|| {
                serde_json::from_str::<serde_json::Value>(text)
                    .ok()
                    .and_then(|value| value.get(POINTER_MEMBER).and_then(|key| key.as_str()).map(str::to_string))
            })
            .flatten();
        match (pointer, key) {
            (Some(pointer), _) => {
                // [R99.8-1] The stored record, with each place moved by the move of its item.
                let found = db.get(Kind::Body, &format!("{BODY_PHASE} {pointer}"), BODY_FORMAT, |payload| {
                    let text = std::str::from_utf8(payload).ok()?;
                    let (head, record) = text.split_once('\n')?;
                    let used: crate::relocate::Used = serde_json::from_str(head).ok()?;
                    match crate::relocate::relocate(record, &used, table) {
                        Ok(None) => out.write_all(record.as_bytes()).ok().map(|()| false),
                        Ok(Some(moved)) => out.write_all(moved.as_bytes()).ok().map(|()| true),
                        Err(_) => None,
                    }
                });
                let Some(was_moved) = found else {
                    drop(out);
                    let _ = std::fs::remove_file(temporary);
                    return Err(MissingBody(pointer).into());
                };
                resolved.from_store += 1;
                resolved.moved += u64::from(was_moved);
            }
            (None, Some(key)) => {
                out.write_all(text.as_bytes())?;
                resolved.fresh.push((key, text.to_string()));
                resolved.new += 1;
                resolved.written += text.len() as u64;
            }
            (None, None) => out.write_all(text.as_bytes())?,
        }
        out.write_all(b"\n")?;
    }
    out.flush()?;
    drop(out);
    Ok(resolved)
}
