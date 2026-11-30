//! Design 104: a pair of items is a pair; each other difference is an entry inside it.
//!
//! - [R104.1-3] The state of a pair: "equal code" (a guarantee: the compare read each body of
//!   the pair and each one is equal under the name map), "a pair with N other entries" (each
//!   other difference is an entry of its own: a new gate, a changed signature, an edit of a
//!   body), or "not compared" (a body of the pair is on one side of the compare only). The pair
//!   holds in each state; only "equal code" is a guarantee of the compiled code.
//! - [R104.1-2] A new `cfg` gate on the path of a moved item is a difference inside the pair:
//!   the line names the gate and the entries of the attribute edits that make it.
//!
//! The pass reads the data of the step: the facts of the pairs, the compare of the bodies, and
//! the entries of the map. No search, no solver.

use semilla_syntax::{ItemKind, Workspace};

mod impls;
mod state;

pub(crate) use impls::impl_moves;
pub(crate) use state::apply;

/// The name of the phase in the timing of a step.
pub const PHASE: &str = "the pairs of items (design 104)";

pub const RULE_GATE: &str = "R104.1-2";
pub const RULE_IMPL: &str = "R104.3-3";
/// [R106.3-1] All maps together (design 106).
pub const RULE_MAPS: &str = "R106.3-1";
pub const RULE_STATE: &str = "R104.1-3";
pub(crate) const RULE_PASS_A: &str = "R106.14-1";

/// True if `path` is `root` or an item in it.
fn under(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with("::") || rest.starts_with('.'))
}

/// The modules and the other owners of a path, from the nearest to the crate root.
fn owners(path: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut current = crate::identity::owner(path);
    while !current.is_empty() {
        out.push(current);
        current = crate::identity::owner(current);
    }
    out
}

/// The header of an impl block in its path: the text after `impl ` with no module and no twin
/// number (`m::impl <&[u8] as Compare<Caseless<u8>>>#1` gives `<&[u8] as Compare<Caseless<u8>>>`).
fn impl_header(path: &str) -> Option<String> {
    let (_, header) = path.split_once("::impl ")?;
    let header = match header.rsplit_once('#') {
        Some((head, number)) if number.chars().all(|c| c.is_ascii_digit()) => head,
        _ => header,
    };
    Some(header.split_whitespace().collect::<String>())
}

/// The changed lines of a step in a range of lines of a file, on one side, and the blank changed
/// lines next to them.
fn changed_in(report: &semilla_core::StepReport, tree: &Workspace, file: &str, old: bool, start: usize, end: usize) -> Vec<usize> {
    let changed: Vec<usize> = report
        .hunks
        .iter()
        .filter(|hunk| hunk.file == file)
        .flat_map(|hunk| {
            let (from, to) = hunk.range(old);
            from..to
        })
        .collect();
    let text: Vec<&str> = tree.rust_files.get(file).map_or_default(|text| text.lines().collect());
    let blank = |line: usize| line >= 1 && text.get(line - 1).is_some_and(|text| text.trim().is_empty());
    let mut out: Vec<usize> = changed.iter().copied().filter(|line| start <= *line && *line <= end).collect();
    let more: Vec<usize> = changed
        .iter()
        .copied()
        .filter(|line| blank(*line) && (out.contains(&(line + 1)) || out.contains(&line.saturating_sub(1))))
        .collect();
    out.extend(more);
    out.sort_unstable();
    out.dedup();
    out
}

/// The impl block of a method: the innermost impl item of the tree whose lines hold the method.
fn block_of<'w>(tree: &'w Workspace, item: &semilla_syntax::Item) -> Option<&'w semilla_syntax::Item> {
    tree.items
        .values()
        .filter(|other| {
            other.kind == ItemKind::Impl && other.file == item.file && other.line_start <= item.line_start && item.line_end <= other.line_end
        })
        .min_by_key(|other| other.line_end - other.line_start)
}
