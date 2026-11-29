//! The contents of the files of a plan step: the takes (by item or by line range), the hunks
//! that each take chooses, and the hand edits.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;
use semilla_syntax::Workspace;

use super::{PlanEdit, overlaps, replace_field, replace_word};
use crate::git::{Hunk, Repo, apply_hunks};

/// The lines of a take: in the target, in the tree before the step, or the whole file.
pub(super) enum TakeRange {
    New(usize, usize),
    Old(usize, usize),
    Whole,
}

/// The two trees of a step and their folders.
pub(super) struct Sides<'a> {
    pub(super) before: &'a str,
    pub(super) target: &'a str,
    pub(super) before_dir: &'a Path,
    pub(super) target_dir: &'a Path,
}

/// The takes of a step by file: an item path gives the lines of the item (in the target, else
/// before the step), `FILE:LINE` or `FILE:START-END` gives lines of the target, and a file gives
/// the whole file. A take that names nothing goes to `problems`.
pub(super) fn take_ranges(
    take: &[String],
    before_ws: &Workspace,
    target_ws: &Workspace,
    problems: &mut Vec<String>,
) -> BTreeMap<String, Vec<(String, TakeRange)>> {
    let mut by_file: BTreeMap<String, Vec<(String, TakeRange)>> = BTreeMap::new();
    for spec in take {
        let spec = spec.trim_start_matches("./");
        let (file, range) = if spec.contains("::") && !spec.contains('/') {
            match (target_ws.items.get(spec), before_ws.items.get(spec)) {
                (Some(item), _) => (item.file.clone(), TakeRange::New(item.line_start, item.line_end)),
                (None, Some(item)) => (item.file.clone(), TakeRange::Old(item.line_start, item.line_end)),
                (None, None) => {
                    problems.push(format!("take {spec}: no item {spec} before the step or in the target"));
                    continue;
                }
            }
        } else {
            match spec.rsplit_once(':') {
                Some((file, lines)) if lines.chars().next().is_some_and(|c| c.is_ascii_digit()) => {
                    let parsed = match lines.split_once('-') {
                        Some((a, b)) => a.parse::<usize>().ok().zip(b.parse::<usize>().ok()),
                        None => lines.parse::<usize>().ok().map(|l| (l, l)),
                    };
                    let Some((lo, hi)) = parsed else {
                        problems.push(format!("take {spec}: use FILE:LINE or FILE:START-END"));
                        continue;
                    };
                    (file.to_string(), TakeRange::New(lo, hi))
                }
                _ => (spec.to_string(), TakeRange::Whole),
            }
        };
        by_file.entry(file).or_default().push((spec.to_string(), range));
    }
    by_file
}

/// The content of each file after the takes: a whole file is its target content, and a file
/// with chosen hunks gets these hunks of the diff. A take that matches no hunk goes to
/// `problems`.
pub(super) fn take_contents(
    repo: &Repo,
    sides: &Sides<'_>,
    by_file: BTreeMap<String, Vec<(String, TakeRange)>>,
    problems: &mut Vec<String>,
) -> Result<BTreeMap<String, Option<String>>> {
    let mut contents: BTreeMap<String, Option<String>> = BTreeMap::new();
    for (file, specs) in by_file {
        let old = std::fs::read_to_string(sides.before_dir.join(&file)).ok();
        let new = std::fs::read_to_string(sides.target_dir.join(&file)).ok();
        if specs.iter().any(|(_, range)| matches!(range, TakeRange::Whole)) {
            if old.is_none() && new.is_none() {
                problems.push(format!("take {file}: no such file before the step or in the target"));
            }
            contents.insert(file, new);
            continue;
        }
        let hunks = repo.hunks(sides.before, sides.target, Some(&file))?;
        let mut chosen: Vec<&Hunk> = Vec::new();
        for (spec, range) in &specs {
            let matching: Vec<&Hunk> = hunks
                .iter()
                .filter(|h| match range {
                    TakeRange::New(lo, hi) => overlaps(h.new_range(), (*lo, *hi)),
                    TakeRange::Old(lo, hi) => overlaps(h.old_range(), (*lo, *hi)),
                    TakeRange::Whole => false,
                })
                .collect();
            if matching.is_empty() {
                problems.push(format!("take {spec}: no remaining hunk matches; `semilla replay status` lists the hunks"));
            }
            for hunk in matching {
                if !chosen.contains(&hunk) {
                    chosen.push(hunk);
                }
            }
        }
        if chosen.is_empty() {
            continue;
        }
        let content = if chosen.len() == hunks.len() {
            new
        } else {
            Some(apply_hunks(old.as_deref().unwrap_or(""), new.as_deref().unwrap_or(""), &chosen))
        };
        contents.insert(file, content);
    }
    Ok(contents)
}

/// Applies the hand edits to the contents of the takes (or to the files before the step). An
/// edit that changes nothing goes to `problems`.
pub(super) fn apply_edits(
    edits: &[PlanEdit],
    before_ws: &Workspace,
    before_dir: &Path,
    contents: &mut BTreeMap<String, Option<String>>,
    problems: &mut Vec<String>,
) {
    for edit in edits {
        let files: Vec<String> = if edit.file == "*" {
            before_ws
                .rust_files
                .keys()
                .cloned()
                .chain(contents.keys().filter(|f| f.as_bytes().ends_with(b".rs")).cloned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        } else {
            vec![edit.file.clone()]
        };
        let mut total = 0;
        for file in files {
            let current = match contents.get(&file) {
                Some(content) => content.clone(),
                None => std::fs::read_to_string(before_dir.join(&file)).ok(),
            };
            let Some(current) = current else {
                if edit.file != "*" {
                    problems.push(format!("edit {file}: no such file"));
                }
                continue;
            };
            if edit.word || edit.field {
                let (changed, count) = if edit.field {
                    replace_field(&current, &edit.find, &edit.replace)
                } else {
                    replace_word(&current, &edit.find, &edit.replace)
                };
                if count > 0 {
                    total += count;
                    contents.insert(file, Some(changed));
                }
            } else {
                match current.matches(&edit.find).count() {
                    1 => {
                        total += 1;
                        contents.insert(file, Some(current.replacen(&edit.find, &edit.replace, 1)));
                    }
                    0 => problems.push(format!("edit {file}: the `find` text is not in the file")),
                    count => problems.push(format!(
                        "edit {file}: the `find` text occurs {count} times; make it unique, or set `word: true`"
                    )),
                }
            }
        }
        if (edit.word || edit.field) && total == 0 {
            problems.push(format!(
                "edit {}: no {} `{}`",
                edit.file,
                if edit.field { "field use of" } else { "whole-word" },
                edit.find
            ));
        }
    }
}
