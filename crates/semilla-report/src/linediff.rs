//! The line diff of a step (design 55.8). The changed lines of a step are the lines that one
//! `git diff -U0` command shows between the old tree and the new tree. Semilla runs the
//! command of [`semilla_core::report::LINE_DIFF_COMMAND`] on a copy of the changed text files
//! of the two trees. The command gets no configuration of the user, and no attribute file.
//! Thus the hunks are the hunks that the command shows for the two trees of the step.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use semilla_core::{Step, StepReport};
use semilla_syntax::Workspace;

/// One hunk of one file, with the numbers of the hunk header: the start and the count of the
/// old side, then of the new side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitHunk {
    /// The start and the count of the old side.
    pub old: (usize, usize),
    /// The start and the count of the new side.
    pub new: (usize, usize),
}

/// One changed file: the text of each tree, or `None` if the tree does not have the file.
struct Texts<'a> {
    old: Option<&'a str>,
    new: Option<&'a str>,
}

/// The variables that can change the result of a git command. Semilla removes each one.
const REMOVED_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_EXTERNAL_DIFF",
    "GIT_DIFF_OPTS",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG",
    "GIT_NAMESPACE",
    "GIT_ATTR_SOURCE",
];

/// A folder that the function removes at its end.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A new empty folder in the temporary folder of the process.
fn scratch() -> Option<Scratch> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    for _ in 0..16 {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos());
        let dir = std::env::temp_dir().join(format!(
            "semilla-linediff-{}-{}-{stamp}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if std::fs::create_dir(&dir).is_ok() {
            return Some(Scratch(dir));
        }
    }
    None
}

/// The options of the command, without `git diff` and without the two trees.
fn options() -> Vec<&'static str> {
    semilla_core::report::LINE_DIFF_COMMAND.split(' ').skip(2).collect()
}

/// Runs the line diff command on the files. The result has the hunks of each file, in the
/// order of the list. `None`: git did not start, or its output is not a diff of the files.
fn git_hunks(files: &[Texts]) -> Option<Vec<Vec<GitHunk>>> {
    if std::env::var_os("SEMILLA_OWN_LINE_DIFF").is_some() {
        return None;
    }
    let scratch = scratch()?;
    let root = &scratch.0;
    // The name of a file is its index: a name has no effect on the lines of a diff, and no
    // file of the trees can be a configuration file or an attribute file of this command.
    for (side, pick) in [("a", 0), ("b", 1)] {
        let dir = root.join(side);
        std::fs::create_dir(&dir).ok()?;
        for (index, texts) in files.iter().enumerate() {
            if let Some(text) = if pick == 0 { texts.old } else { texts.new } {
                std::fs::write(dir.join(index.to_string()), text).ok()?;
            }
        }
    }
    let output = run(root)?;
    let mut out = vec![Vec::new(); files.len()];
    let mut current: Option<usize> = None;
    for line in output.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            // `diff --git a/a/12 b/b/12`: the index is the last part of the line.
            let index: usize = rest.rsplit('/').next()?.parse().ok()?;
            if index >= files.len() {
                return None;
            }
            current = Some(index);
        } else if let Some(rest) = line.strip_prefix("@@ -") {
            let (old, rest) = rest.split_once(" +")?;
            let (new, _) = rest.split_once(" @@")?;
            out[current?].push(GitHunk {
                old: header_side(old)?,
                new: header_side(new)?,
            });
        }
    }
    // The check of the output: the lines that are in no hunk are equal lines of the two texts.
    for (texts, hunks) in files.iter().zip(&out) {
        if !agrees(texts, hunks) {
            return None;
        }
    }
    Some(out)
}

/// One side of a hunk header: `START,COUNT`, or `START` for the count 1.
fn header_side(text: &str) -> Option<(usize, usize)> {
    match text.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}

/// The command on the folders `a` and `b` of `root`.
fn run(root: &Path) -> Option<String> {
    let mut command = Command::new("git");
    command.arg("--no-pager");
    for setting in [
        "core.quotePath=false",
        "core.autocrlf=false",
        "core.safecrlf=false",
        "core.attributesFile=/dev/null",
        "core.fsmonitor=false",
    ] {
        command.arg("-c").arg(setting);
    }
    command.arg("diff").arg("--no-index");
    command.args(options());
    command.args(["--src-prefix=a/", "--dst-prefix=b/", "a", "b"]);
    for name in REMOVED_ENV {
        command.env_remove(name);
    }
    command
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C");
    // Git does not look for a repository above the folder.
    command.env("GIT_CEILING_DIRECTORIES", root);
    command.current_dir(root).stdin(Stdio::null()).stderr(Stdio::null());
    let output = command.output().ok()?;
    // The exit code of `git diff --no-index`: 0 (no difference) or 1 (a difference).
    if !matches!(output.status.code(), Some(0 | 1)) {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The lines of a text, each with its line ending.
fn full_lines(text: Option<&str>) -> Vec<&str> {
    text.map_or_default(|text| text.split_inclusive('\n').collect())
}

/// True if the hunks are a diff of the two texts: the hunks are in order, and each line that is
/// in no hunk is equal in the two texts.
fn agrees(texts: &Texts, hunks: &[GitHunk]) -> bool {
    let (old, new) = (full_lines(texts.old), full_lines(texts.new));
    let (mut a, mut b) = (0, 0);
    for hunk in hunks {
        // A side with the count 0 has the number of the line before the hunk.
        let start = |side: (usize, usize)| if side.1 == 0 { side.0 } else { side.0.saturating_sub(1) };
        let (next_a, next_b) = (start(hunk.old), start(hunk.new));
        if next_a < a || next_b < b || next_a - a != next_b - b || next_a + hunk.old.1 > old.len() || next_b + hunk.new.1 > new.len() {
            return false;
        }
        if old[a..next_a] != new[b..next_b] {
            return false;
        }
        (a, b) = (next_a + hunk.old.1, next_b + hunk.new.1);
    }
    old[a..] == new[b..]
}

/// The limit of the edit distance of one diff. A diff above the limit has no equal line (or
/// token) between its equal start and its equal end: each line there is a changed line.
const DISTANCE_LIMIT: usize = 2000;

/// The pairs of equal elements of two lists, in order (the diff of Myers). `eq(i, j)` compares
/// element `i` of the first list with element `j` of the second list.
#[must_use]
pub fn matches(n: usize, m: usize, eq: &impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
    let mut start = 0;
    while start < n && start < m && eq(start, start) {
        start += 1;
    }
    let mut end = 0;
    while end < n - start && end < m - start && eq(n - 1 - end, m - 1 - end) {
        end += 1;
    }
    let mut out: Vec<(usize, usize)> = (0..start).map(|index| (index, index)).collect();
    out.extend(
        middle(n - start - end, m - start - end, &|i, j| eq(start + i, start + j))
            .into_iter()
            .map(|(i, j)| (start + i, start + j)),
    );
    out.extend((0..end).map(|index| (n - end + index, m - end + index)));
    out
}

// The names follow the paper of Myers (1986): `n`, `m`, `k`, and the points `x`, `y`. The
// casts follow the paper too: a position below 0 compares as a large unsigned value, so it is
// outside the lists.
#[allow(clippy::many_single_char_names, clippy::cast_possible_wrap, clippy::cast_sign_loss)]
fn middle(n: usize, m: usize, eq: &impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
    if n == 0 || m == 0 {
        return Vec::new();
    }
    let max = (n + m).min(DISTANCE_LIMIT) as isize;
    let offset = max + 1;
    // For each diagonal `k` (x - y): the last x of the path with the current distance.
    let mut ends = vec![0isize; 2 * offset as usize + 1];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for distance in 0..=max {
        // The row before this distance: the diagonals from -(distance + 1) to distance + 1.
        trace.push(ends[(offset - distance - 1) as usize..=(offset + distance + 1) as usize].to_vec());
        let mut k = -distance;
        while k <= distance {
            let get = |k: isize| ends[(offset + k) as usize];
            let mut x = if down(get, k, distance) { get(k + 1) } else { get(k - 1) + 1 };
            let mut y = x - k;
            while (x as usize) < n && (y as usize) < m && eq(x as usize, y as usize) {
                x += 1;
                y += 1;
            }
            ends[(offset + k) as usize] = x;
            if x as usize >= n && y as usize >= m {
                // The walk back: each run on a diagonal gives pairs of equal elements.
                let mut out = Vec::new();
                let (mut x, mut y) = (n as isize, m as isize);
                for back in (0..=distance).rev() {
                    let k = x - y;
                    if back == 0 {
                        while x > 0 {
                            x -= 1;
                            y -= 1;
                            out.push((x as usize, y as usize));
                        }
                        break;
                    }
                    let row = &trace[back as usize];
                    let get = |k: isize| row[(k + back + 1) as usize];
                    // The path comes from the diagonal `before` with one step, then a run.
                    let before = if down(get, k, back) { k + 1 } else { k - 1 };
                    let from_x = get(before);
                    let run_start = if before > k { from_x } else { from_x + 1 };
                    while x > run_start {
                        x -= 1;
                        y -= 1;
                        out.push((x as usize, y as usize));
                    }
                    (x, y) = (from_x, from_x - before);
                }
                out.reverse();
                return out;
            }
            k += 2;
        }
    }
    Vec::new()
}

/// The path to diagonal `k` at `distance` comes down from diagonal `k + 1` (else across from
/// `k - 1`). `row(k)` is the last x on diagonal `k` of the row before.
fn down(row: impl Fn(isize) -> isize, k: isize, distance: isize) -> bool {
    k == -distance || (k != distance && row(k - 1) < row(k + 1))
}

/// The hunks of the diff of Semilla, in the form of the command: the result if git gives no
/// line diff. A line is equal only with an equal line ending, as in git.
fn own_hunks(texts: &Texts) -> Vec<GitHunk> {
    let (old, new) = (full_lines(texts.old), full_lines(texts.new));
    let mut out = Vec::new();
    let (mut a, mut b) = (0, 0);
    let end = (old.len(), new.len());
    for (i, j) in matches(old.len(), new.len(), &|i, j| old[i] == new[j])
        .into_iter()
        .chain(std::iter::once(end))
    {
        if i > a || j > b {
            let side = |from: usize, to: usize| if to > from { (from + 1, to - from) } else { (from, 0) };
            out.push(GitHunk {
                old: side(a, i),
                new: side(b, j),
            });
        }
        (a, b) = (i + 1, j + 1);
    }
    out
}

/// One file with a different text in the two trees of a step.
pub struct ChangedFile<'w> {
    /// The path of the file.
    pub file: &'w String,
    /// The text of the old tree, or `None` if the old tree does not have the file.
    pub old: Option<&'w String>,
    /// The text of the new tree, or `None` if the new tree does not have the file.
    pub new: Option<&'w String>,
    /// The hunks of the line diff command.
    pub hunks: Vec<GitHunk>,
}

/// The line diff of a step (design 55.8): each file with a different text in the two trees,
/// with the hunks of the line diff command.
pub struct StepLines<'w> {
    /// Each changed file: its path, its old text, its new text, and its hunks.
    pub files: Vec<ChangedFile<'w>>,
    /// True if git gave no line diff: then the hunks are the hunks of the diff of Semilla.
    pub own: bool,
}

impl<'w> StepLines<'w> {
    /// The line diff of the two trees of a step.
    #[must_use]
    pub fn of(before: &'w Workspace, after: &'w Workspace) -> Self {
        fn text<'w>(workspace: &'w Workspace, file: &str) -> Option<&'w String> {
            workspace.rust_files.get(file).or_else(|| workspace.other_files.get(file))
        }
        let mut files: BTreeSet<&String> = BTreeSet::new();
        for workspace in [before, after] {
            files.extend(workspace.rust_files.keys());
            files.extend(workspace.other_files.keys());
        }
        let changed: Vec<(&String, Option<&String>, Option<&String>)> = files
            .into_iter()
            .map(|file| (file, text(before, file), text(after, file)))
            .filter(|(_, old, new)| old != new)
            .collect();
        let texts: Vec<Texts> = changed
            .iter()
            .map(|(_, old, new)| Texts {
                old: old.map(String::as_str),
                new: new.map(String::as_str),
            })
            .collect();
        let (hunks, own) = if texts.is_empty() {
            (Vec::new(), false)
        } else {
            match git_hunks(&texts) {
                Some(hunks) => (hunks, false),
                None => (texts.iter().map(own_hunks).collect(), true),
            }
        };
        let files = changed
            .into_iter()
            .zip(hunks)
            .map(|((file, old, new), hunks)| ChangedFile { file, old, new, hunks })
            .collect();
        StepLines { files, own }
    }

    /// Writes the hunks of the line diff command and the trees of the diff into the report.
    pub fn report(&self, step: &Step, report: &mut StepReport) {
        // Design 55.8: the hunks of the line diff command are a part of the report. A tag place
        // selects these hunks.
        report.own_diff = self.own;
        if !step.tree_before.is_empty() && !step.tree_after.is_empty() {
            report.diff_trees = vec![step.tree_before.clone(), step.tree_after.clone()];
        }
        report.hunks = self
            .files
            .iter()
            .flat_map(|changed| {
                changed.hunks.iter().map(move |hunk| semilla_core::report::DiffHunk {
                    file: changed.file.clone(),
                    old_start: hunk.old.0,
                    old_count: hunk.old.1,
                    new_start: hunk.new.0,
                    new_count: hunk.new.1,
                })
            })
            .collect();
    }

    /// The count of the changed lines: the count of the lines of the hunks. Each line of a hunk
    /// is a line of a text of the step, so the sum is not more than the count of these lines.
    #[must_use]
    pub fn changed_lines(&self) -> usize {
        self.files
            .iter()
            .flat_map(|changed| &changed.hunks)
            .map(|hunk| hunk.old.1 + hunk.new.1)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_gives_the_hunks_of_each_file() {
        let files = [
            Texts {
                old: Some("a\nb\nc\n"),
                new: Some("a\nB\nc\nd\n"),
            },
            Texts {
                old: None,
                new: Some("new\n"),
            },
            Texts {
                old: Some("x\ny\n"),
                new: None,
            },
            Texts {
                old: Some("1\n2\n3\n"),
                new: Some("1\n3\n"),
            },
        ];
        let hunks = git_hunks(&files).expect("git runs");
        assert_eq!(hunks[0], [GitHunk { old: (2, 1), new: (2, 1) }, GitHunk { old: (3, 0), new: (4, 1) }]);
        assert_eq!(hunks[1], [GitHunk { old: (0, 0), new: (1, 1) }]);
        assert_eq!(hunks[2], [GitHunk { old: (1, 2), new: (0, 0) }]);
        assert_eq!(hunks[3], [GitHunk { old: (2, 1), new: (1, 0) }]);
        // A line with a different line ending is a changed line of git.
        let hunks = git_hunks(&[Texts {
            old: Some("a\r\nb\n"),
            new: Some("a\nb\n"),
        }])
        .unwrap();
        assert_eq!(hunks[0], [GitHunk { old: (1, 1), new: (1, 1) }]);
        // Negative: equal texts have no hunk.
        assert_eq!(
            git_hunks(&[Texts {
                old: Some("a\n"),
                new: Some("a\n")
            }])
            .unwrap()[0],
            []
        );
    }

    #[test]
    fn hunks_that_are_not_a_diff_of_the_texts_do_not_agree() {
        let texts = Texts {
            old: Some("a\nb\nc\n"),
            new: Some("a\nB\nc\n"),
        };
        assert!(agrees(&texts, &[GitHunk { old: (2, 1), new: (2, 1) }]));
        // Negative: the hunk is at a line that is equal, and the changed line is in no hunk.
        assert!(!agrees(&texts, &[GitHunk { old: (1, 1), new: (1, 1) }]));
        assert!(!agrees(&texts, &[]));
        assert!(!agrees(&texts, &[GitHunk { old: (2, 5), new: (2, 1) }]));
    }

    fn pairs(a: &str, b: &str) -> Vec<(usize, usize)> {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        matches(a.len(), b.len(), &|i, j| a[i] == b[j])
    }

    #[test]
    fn the_diff_gives_the_pairs_of_equal_elements() {
        assert_eq!(pairs("abc", "abc"), [(0, 0), (1, 1), (2, 2)]);
        assert_eq!(pairs("abc", "axc"), [(0, 0), (2, 2)]);
        assert_eq!(pairs("abcd", "ad"), [(0, 0), (3, 1)]);
        assert_eq!(pairs("ad", "abcd"), [(0, 0), (1, 3)]);
        assert_eq!(pairs("", "ab"), []);
        // Each pair is a pair of equal elements, in order, and the count is the longest.
        for (a, b, length) in [
            ("abcabba", "cbabac", 4),
            ("xaxbxcx", "abc", 3),
            ("abcdef", "badcfe", 3),
            ("aaaa", "aa", 2),
            ("abc", "def", 0),
        ] {
            let found = pairs(a, b);
            assert_eq!(found.len(), length, "{a} {b}");
            assert!(found.windows(2).all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1), "{a} {b}");
            assert!(found.iter().all(|(i, j)| a.as_bytes()[*i] == b.as_bytes()[*j]), "{a} {b}");
        }
    }
}
