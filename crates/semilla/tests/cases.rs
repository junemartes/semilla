//! The case set (design 57.3) and the properties of each case (design 57.4).
//!
//! Each file `tests/cases/GROUP/NAME.case` is one small change: the files of the old tree, the
//! files of the new tree with the tree intent file `.semilla/intent/step.intent`, the options of
//! `semilla step`, the checks of the case, and the expected text of the step. The runner makes
//! the two trees, runs the step, and compares the full result with the expected text. Then it
//! checks the properties that hold for each step: the same result each time, the store (the
//! index, the stored path, the stored items, the step after the step), and the readers of an
//! accepted step.
//!
//! `SEMILLA_CASES_WRITE=1` writes the expected texts again. `SEMILLA_CASES=TEXT` runs only the
//! cases whose name `GROUP/NAME` has the text.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The names of the checks. A line `known_failure: NAME: CAUSE` of a case names one of them.
const CHECKS: &[&str] = &[
    "expected",
    "exit",
    "must_match",
    "must_not_match",
    "same_result",
    "reader",
    "typed_reader",
    "review_lines",
    "graph_lines",
    "index",
    "stored_path",
    "empty_store",
    "stored_items",
    "next_step",
];

/// One case of the set.
struct Case {
    /// `GROUP/NAME`.
    id: String,
    file: PathBuf,
    options: Vec<String>,
    /// [R118-5] The commands that run after the step (`command: ARGS`, the words of a
    /// `semilla` command). Each output is a part of the expected text.
    commands: Vec<String>,
    exit: Option<i32>,
    must_match: Vec<String>,
    must_not_match: Vec<String>,
    /// The known failures: the name of the check and the cause.
    known: Vec<(String, String)>,
    old: BTreeMap<String, Vec<u8>>,
    new: BTreeMap<String, Vec<u8>>,
    /// [R91.3-1] The files of the tree of a step after the step of the case (the side `next`:
    /// the new tree with these files). Empty: the case has one step.
    next: BTreeMap<String, Vec<u8>>,
    /// The text of the file before the expected text.
    head: String,
    expected: Option<String>,
}

fn base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let (mut bits, mut count) = (0u32, 0);
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '=') {
        let value = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            _ => return Err(format!("`{c}` is not a base64 character")),
        };
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push(u8::try_from(bits >> count).expect("fewer than 8 bits are above `count`"));
            bits &= (1 << count) - 1;
        }
    }
    Ok(out)
}

impl Case {
    fn parse(id: &str, file: &Path, text: &str) -> Result<Case, String> {
        const EXPECTED: &str = "=== expected\n";
        let mut case = Case {
            id: id.to_string(),
            file: file.to_path_buf(),
            options: Vec::new(),
            commands: Vec::new(),
            exit: None,
            must_match: Vec::new(),
            must_not_match: Vec::new(),
            known: Vec::new(),
            old: BTreeMap::new(),
            new: BTreeMap::new(),
            next: BTreeMap::new(),
            head: String::new(),
            expected: None,
        };
        let (head, expected) = match text.find(&format!("\n{EXPECTED}")) {
            Some(at) => (&text[..=at], Some(text[at + 1 + EXPECTED.len()..].to_string())),
            None => (text, None),
        };
        if !head.is_empty() && !head.ends_with('\n') {
            return Err("the last line before the expected text has no line end".into());
        }
        case.head = head.to_string();
        case.expected = expected;
        // The sections: a line `=== SIDE PATH` and the lines of the file.
        let mut section: Option<(String, String)> = None;
        let close = |case: &mut Case, section: Option<(String, String)>| -> Result<(), String> {
            let Some((title, body)) = section else { return Ok(()) };
            let (side, rest) = title.split_once(' ').ok_or(format!("the section `{title}` has no path"))?;
            let forms = [" (base64)", " (no line end at the end)", " (each line ends with CR LF)"];
            let form = forms.iter().position(|form| rest.ends_with(form));
            let path = form.map_or(rest, |form| &rest[..rest.len() - forms[form].len()]).to_string();
            let bytes = match form {
                Some(0) => base64(&body)?,
                Some(1) => body.strip_suffix('\n').unwrap_or(&body).as_bytes().to_vec(),
                Some(_) => body.replace('\n', "\r\n").into_bytes(),
                None => body.into_bytes(),
            };
            match side {
                "old" => case.old.insert(path, bytes).map(|_| ()),
                "new" => case.new.insert(path, bytes).map(|_| ()),
                "next" => case.next.insert(path, bytes).map(|_| ()),
                "both" => case.old.insert(path.clone(), bytes.clone()).or(case.new.insert(path, bytes)).map(|_| ()),
                _ => return Err(format!("the section `{title}` has no side `old`, `new`, `both`, or `next`")),
            }
            .map_or(Ok(()), |()| Err(format!("the section `{title}` names a file two times")))
        };
        for line in head.split_inclusive('\n') {
            if let Some(title) = line.strip_prefix("=== ") {
                close(&mut case, section.take())?;
                section = Some((title.trim_end_matches('\n').to_string(), String::new()));
            } else if let Some((_, body)) = &mut section {
                body.push_str(line);
            } else {
                let line = line.trim_end_matches('\n');
                let (key, value) = line.split_once(": ").ok_or(format!("the line `{line}` has no key"))?;
                match key {
                    "note" => {}
                    // A marker of the rule index (design 57.6): no test reads it now; the line stays.
                    "rule+" | "rule-" => {
                        if value.split_whitespace().next().is_none()
                            || !value.split_whitespace().all(|name| name.starts_with('R') && name.contains('-'))
                        {
                            return Err(format!("the marker `{line}` names no identity of a rule"));
                        }
                    }
                    "option" => case.options.push(value.to_string()),
                    "command" => case.commands.push(value.to_string()),
                    "exit" => case.exit = Some(value.parse().map_err(|_| format!("`{value}` is not an exit code"))?),
                    "must_match" => case.must_match.push(value.to_string()),
                    "must_not_match" => case.must_not_match.push(value.to_string()),
                    "known_failure" => {
                        let (check_name, reason) = value.split_once(": ").ok_or(format!("the known failure `{value}` has no cause"))?;
                        if !CHECKS.contains(&check_name) || reason.trim().is_empty() {
                            return Err(format!("the known failure `{value}` names no check of {CHECKS:?}, or it has no cause"));
                        }
                        case.known.push((check_name.to_string(), reason.to_string()));
                    }
                    _ => return Err(format!("the line `{line}` has a key that the runner does not know")),
                }
            }
        }
        close(&mut case, section.take())?;
        if !case.new.contains_key(TREE_INTENT) {
            return Err(format!("the case has no tree intent file `{TREE_INTENT}` in the new tree"));
        }
        Ok(case)
    }
}

/// A small matcher for the regular expressions of the cases. It knows: a literal, `.`, a
/// class `[…]`, the escapes `\d \w \s \D \W \S`, a group with `|`, the counts `* + ? {m,n}`,
/// the anchors `^ $`, and the flags `(?i)`, `(?m)`, `(?s)` at the start. Each other form is an
/// error: the runner never reads a form with a different meaning.
mod casetree;

mod pattern {
    #[derive(Debug)]
    enum Node {
        Char(char),
        Any,
        Set(Vec<(char, char)>, bool),
        Start,
        End,
        Group(Vec<Vec<Node>>),
        Repeat(Box<Node>, usize, Option<usize>),
    }

    pub(crate) struct Pattern {
        nodes: Vec<Vec<Node>>,
        fold: bool,
        lines: bool,
        dot_all: bool,
    }

    struct Parser {
        chars: Vec<char>,
        at: usize,
    }

    fn class(c: char) -> Option<(Vec<(char, char)>, bool)> {
        let ranges = match c.to_ascii_lowercase() {
            'd' => vec![('0', '9')],
            'w' => vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')],
            's' => vec![(' ', ' '), ('\t', '\t'), ('\n', '\n'), ('\r', '\r')],
            _ => return None,
        };
        Some((ranges, c.is_ascii_uppercase()))
    }

    impl Parser {
        fn alternatives(&mut self) -> Result<Vec<Vec<Node>>, String> {
            let mut all = vec![Vec::new()];
            while let Some(&c) = self.chars.get(self.at) {
                match c {
                    ')' => break,
                    '|' => {
                        self.at += 1;
                        all.push(Vec::new());
                    }
                    _ => {
                        let node = self.counted()?;
                        all.last_mut().unwrap().push(node);
                    }
                }
            }
            Ok(all)
        }

        fn counted(&mut self) -> Result<Node, String> {
            let atom = self.atom()?;
            let (min, max) = match self.chars.get(self.at) {
                Some('*') => (0, None),
                Some('+') => (1, None),
                Some('?') => (0, Some(1)),
                Some('{') => {
                    let end = (self.at..self.chars.len())
                        .find(|at| self.chars[*at] == '}')
                        .ok_or("a count `{` has no end")?;
                    let text: String = self.chars[self.at + 1..end].iter().collect();
                    let number = |text: &str| text.parse::<usize>().map_err(|_| format!("`{text}` is not a count"));
                    let range = match text.split_once(',') {
                        Some((min, "")) => (number(min)?, None),
                        Some((min, max)) => (number(min)?, Some(number(max)?)),
                        None => (number(&text)?, Some(number(&text)?)),
                    };
                    self.at = end;
                    range
                }
                _ => return Ok(atom),
            };
            self.at += 1;
            if matches!(self.chars.get(self.at), Some('?' | '+')) {
                return Err("a lazy count or a possessive count is not a known form".into());
            }
            if matches!(atom, Node::Start | Node::End) {
                return Err("a count after an anchor is not a known form".into());
            }
            Ok(Node::Repeat(Box::new(atom), min, max))
        }

        fn atom(&mut self) -> Result<Node, String> {
            let c = self.chars[self.at];
            self.at += 1;
            Ok(match c {
                '.' => Node::Any,
                '^' => Node::Start,
                '$' => Node::End,
                '*' | '+' | '?' | '{' => return Err(format!("`{c}` has nothing before it")),
                '(' => {
                    if self.chars.get(self.at) == Some(&'?') {
                        if self.chars.get(self.at + 1) != Some(&':') {
                            return Err("a group `(?…` is not a known form".into());
                        }
                        self.at += 2;
                    }
                    let inner = self.alternatives()?;
                    if self.chars.get(self.at) != Some(&')') {
                        return Err("a group has no end".into());
                    }
                    self.at += 1;
                    Node::Group(inner)
                }
                '[' => {
                    let not = self.chars.get(self.at) == Some(&'^');
                    self.at += usize::from(not);
                    let mut ranges = Vec::new();
                    let mut first = true;
                    loop {
                        let c = *self.chars.get(self.at).ok_or("a class has no end")?;
                        self.at += 1;
                        if c == ']' && !first {
                            break;
                        }
                        first = false;
                        let low = if c == '\\' {
                            let escape = *self.chars.get(self.at).ok_or("an escape has no character")?;
                            self.at += 1;
                            if let Some((inner, false)) = class(escape) {
                                ranges.extend(inner);
                                continue;
                            }
                            literal(escape)?
                        } else {
                            c
                        };
                        if self.chars.get(self.at) == Some(&'-') && self.chars.get(self.at + 1).is_some_and(|c| *c != ']') {
                            let high = self.chars[self.at + 1];
                            if high == '\\' {
                                return Err("an escape at the end of a range is not a known form".into());
                            }
                            self.at += 2;
                            ranges.push((low, high));
                        } else {
                            ranges.push((low, low));
                        }
                    }
                    Node::Set(ranges, not)
                }
                '\\' => {
                    let escape = *self.chars.get(self.at).ok_or("an escape has no character")?;
                    self.at += 1;
                    match class(escape) {
                        Some((ranges, not)) => Node::Set(ranges, not),
                        None => Node::Char(literal(escape)?),
                    }
                }
                c => Node::Char(c),
            })
        }
    }

    fn literal(escape: char) -> Result<char, String> {
        match escape {
            'n' => Ok('\n'),
            't' => Ok('\t'),
            'r' => Ok('\r'),
            c if c.is_ascii_alphanumeric() => Err(format!("the escape `\\{c}` is not a known form")),
            c => Ok(c),
        }
    }

    impl Pattern {
        pub(crate) fn new(text: &str) -> Result<Pattern, String> {
            let mut pattern = Pattern {
                nodes: Vec::new(),
                fold: false,
                lines: false,
                dot_all: false,
            };
            let mut rest = text;
            while let Some(flags) = rest
                .strip_prefix("(?")
                .and_then(|tail| tail.split_once(')'))
                .filter(|(flags, _)| !flags.is_empty() && flags.chars().all(|c| "ims".contains(c)))
            {
                pattern.fold |= flags.0.contains('i');
                pattern.lines |= flags.0.contains('m');
                pattern.dot_all |= flags.0.contains('s');
                rest = flags.1;
            }
            let mut parser = Parser {
                chars: rest.chars().collect(),
                at: 0,
            };
            pattern.nodes = parser
                .alternatives()
                .map_err(|error| format!("the regular expression `{text}`: {error}"))?;
            if parser.at != parser.chars.len() {
                return Err(format!("the regular expression `{text}`: a `)` has no start"));
            }
            Ok(pattern)
        }

        /// True if the pattern matches at a position of the text (a search, not a full match).
        pub(crate) fn finds(&self, text: &str) -> bool {
            let chars: Vec<char> = text.chars().collect();
            (0..=chars.len()).any(|start| self.alternatives(&self.nodes, &chars, start, &mut |_| true))
        }

        fn alternatives(&self, all: &[Vec<Node>], text: &[char], at: usize, then: &mut dyn FnMut(usize) -> bool) -> bool {
            all.iter().any(|nodes| self.sequence(nodes, text, at, then))
        }

        fn sequence(&self, nodes: &[Node], text: &[char], at: usize, then: &mut dyn FnMut(usize) -> bool) -> bool {
            let Some((first, rest)) = nodes.split_first() else { return then(at) };
            match first {
                Node::Repeat(inner, min, max) => self.repeat(inner, (*min, *max), 0, text, at, &mut |next| self.sequence(rest, text, next, then)),
                Node::Group(all) => self.alternatives(all, text, at, &mut |next| self.sequence(rest, text, next, then)),
                single => self.one(single, text, at).is_some_and(|next| self.sequence(rest, text, next, then)),
            }
        }

        fn repeat(
            &self,
            inner: &Node,
            (min, max): (usize, Option<usize>),
            count: usize,
            text: &[char],
            at: usize,
            then: &mut dyn FnMut(usize) -> bool,
        ) -> bool {
            // The longest match first, as in the usual engines.
            if max.is_none_or(|max| count < max)
                && self.sequence(std::slice::from_ref(inner), text, at, &mut |next| {
                    next > at && self.repeat(inner, (min, max), count + 1, text, next, then)
                })
            {
                return true;
            }
            count >= min && then(at)
        }

        fn one(&self, node: &Node, text: &[char], at: usize) -> Option<usize> {
            let fold = |c: char| if self.fold { c.to_lowercase().next().unwrap_or(c) } else { c };
            match node {
                Node::Start => (at == 0 || (self.lines && text[at - 1] == '\n')).then_some(at),
                Node::End => (at == text.len() || (self.lines && text[at] == '\n') || (at + 1 == text.len() && text[at] == '\n')).then_some(at),
                Node::Any => text.get(at).filter(|c| self.dot_all || **c != '\n').map(|_| at + 1),
                Node::Char(c) => text.get(at).filter(|found| fold(**found) == fold(*c)).map(|_| at + 1),
                Node::Set(ranges, not) => {
                    let found = *text.get(at)?;
                    let inside = ranges.iter().any(|(low, high)| {
                        (*low..=*high).contains(&found)
                            || (self.fold
                                && ((*low..=*high).contains(&found.to_ascii_lowercase()) || (*low..=*high).contains(&found.to_ascii_uppercase())))
                    });
                    (inside != *not).then_some(at + 1)
                }
                Node::Group(_) | Node::Repeat(..) => unreachable!("the sequence takes these nodes"),
            }
        }
    }
}

use pattern::Pattern;

/// The result of one command.
#[derive(Clone, PartialEq)]
struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Run {
    /// The text of the result for an expected text and for a compare of two runs.
    fn text(&self) -> String {
        let mut text = format!("exit: {}\n{}", self.code, self.stdout);
        if !text.ends_with('\n') {
            text.push_str("\n(no line end at the end of the output)\n");
        }
        if !self.stderr.is_empty() {
            text.push_str("=== stderr\n");
            text.push_str(&self.stderr);
            if !text.ends_with('\n') {
                text.push('\n');
            }
        }
        text
    }

    /// The final text of the run: the output, then the error output.
    fn all(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// The variables of git for each command of a case: no configuration of the user or of the
/// system, and a fixed author and date. So each machine gets the same trees.
fn git_env(command: &mut Command) {
    for (key, value) in [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_AUTHOR_NAME", "Case"),
        ("GIT_AUTHOR_EMAIL", "case@example.com"),
        ("GIT_COMMITTER_NAME", "Case"),
        ("GIT_COMMITTER_EMAIL", "case@example.com"),
        ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
        ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
    ] {
        command.env(key, value);
    }
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    // No background maintenance: after a commit, a new git starts a maintenance process that makes
    // a lock file in `.git` for a short time, and the copy of the repository can meet that file.
    command
        .current_dir(repo)
        .args([
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.quotePath=false",
            "-c",
            "core.safecrlf=false",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
        ])
        .args(args);
    git_env(&mut command);
    let output = command.output().map_err(|error| format!("git does not start: {error}"))?;
    if !output.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// A text with no hash and no path of this machine: the commit of the base, each tree, the
/// folder of the repository, and the folder of the cache.
fn normal(text: &str, folder: &Path) -> String {
    let mut text = text.to_string();
    for (path, name) in [
        (folder.join("repo"), "<REPO>"),
        (folder.join("cache"), "<CACHE>"),
        (folder.to_path_buf(), "<FOLDER>"),
    ] {
        text = text.replace(&path.to_string_lossy().to_string(), name);
    }
    let chars: Vec<char> = text.chars().collect();
    let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let word_start = at == 0 || !chars[at - 1].is_alphanumeric();
        let end = (at..chars.len()).find(|index| !hex(chars[*index])).unwrap_or(chars.len());
        let word_end = end == chars.len() || !chars[end].is_alphanumeric();
        let before: String = chars[at.saturating_sub(6)..at].iter().collect();
        if word_start && word_end && end - at == 40 {
            out.push_str("<TREE>");
            at = end;
        } else if word_start && word_end && (7..=12).contains(&(end - at)) && (before.ends_with("base `") || before.ends_with("HEAD `")) {
            out.push_str("<COMMIT>");
            at = end;
        } else {
            let stop = end.max(at + 1);
            out.extend(&chars[at..stop]);
            at = stop;
        }
    }
    // The time of a build check changes with each run: `build check: RESULT (1.2 s)`.
    out.lines()
        .map(|line| {
            match line
                .strip_prefix("build check: ")
                .and_then(|rest| rest.strip_suffix(" s)"))
                .and_then(|rest| rest.rsplit_once(" ("))
            {
                Some((result, time)) if time.parse::<f64>().is_ok() => format!("build check: {result} (<TIME>)"),
                // [R137-6] A step with a tree intent file has no compiled build: its build
                // check that fails has its own time.
                _ => match line.strip_prefix("  ✗ build check: fails (").and_then(|rest| rest.split_once(" s): ")) {
                    Some((time, rest)) if time.parse::<f64>().is_ok() => format!("  ✗ build check: fails (<TIME>): {rest}"),
                    _ => line.to_string(),
                },
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + if out.ends_with('\n') { "\n" } else { "" }
}

/// A copy of a folder. A file that goes away during the copy is not an error: git removes a lock
/// file at any time, and the copy does not need it.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let copied = match entry.file_type() {
            Ok(kind) if kind.is_dir() => copy_dir(&entry.path(), &target),
            Ok(_) => std::fs::copy(entry.path(), &target).map(|_| ()),
            Err(error) => Err(error),
        };
        match copied {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            other => other?,
        }
    }
    Ok(())
}

/// A line diff of two texts for a message.
fn difference(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, String::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if j < b.len() && (i == a.len() || table[i][j + 1] >= table[i + 1][j]) {
            let _ = writeln!(out, "    + {}", b[j]);
            j += 1;
        } else {
            let _ = writeln!(out, "    - {}", a[i]);
            i += 1;
        }
    }
    out
}

/// The complete record folders below a cache folder, by their name (the level, the
/// configuration, and the tool settings): `.../mir/TREE/NAME/.complete`.
fn record_folders(cache: &Path) -> BTreeMap<String, Vec<PathBuf>> {
    fn walk(dir: &Path, out: &mut BTreeMap<String, Vec<PathBuf>>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let in_mir = path
                .parent()
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .is_some_and(|name| name == "mir");
            if in_mir && path.join(".complete").is_file() {
                out.entry(entry.file_name().to_string_lossy().into_owned()).or_default().push(path);
            } else {
                walk(&path, out);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(cache, &mut out);
    out
}

/// A rename map for two trees: each body that only the old tree has, with a body that only the new
/// tree has and that has the same content hash.
fn equal_bodies(old: &[semilla_normal::BodyRecord], new: &[semilla_normal::BodyRecord]) -> BTreeMap<String, String> {
    let [old, new] = [old, new].map(semilla_normal::body_hashes);
    let added: BTreeMap<&String, &String> = new
        .iter()
        .filter(|(name, _)| !old.contains_key(*name))
        .map(|(name, hash)| (hash, name))
        .collect();
    old.iter()
        .filter(|(name, _)| !new.contains_key(*name))
        .filter_map(|(name, hash)| Some((name.clone(), (*added.get(hash)?).clone())))
        .collect()
}

/// The records of a record folder with the facts of the index of each file (the read of the
/// store), in the order of the full read.
fn index_records(folder: &Path) -> Result<Vec<semilla_normal::BodyRecord>, String> {
    let files = semilla_normal::unit_order(
        std::fs::read_dir(folder)
            .map_err(|error| error.to_string())?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "jsonl"))
            .collect(),
    );
    let mut out = Vec::new();
    for file in files {
        let bytes = std::fs::read(&file).map_err(|error| error.to_string())?;
        let handle = std::sync::Arc::new(std::fs::File::open(&file).map_err(|error| error.to_string())?);
        if let Some((index, _)) = semilla_normal::index::build(&bytes, Some(&handle)) {
            out.extend(semilla_normal::index::records(&index, Some(&handle)).ok_or("an index does not decode")?);
        } else {
            let text = String::from_utf8_lossy(&bytes);
            let unit = semilla_normal::unit_settings(&text);
            out.extend(
                semilla_normal::parse_records(&text)
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .map(|mut record| {
                        record.unit.clone_from(&unit);
                        record
                    }),
            );
        }
    }
    Ok(out)
}

/// The counts of the record folders and of the pairs of folders that property 15 checked.
static INDEX_FOLDERS: AtomicUsize = AtomicUsize::new(0);
static INDEX_PAIRS: AtomicUsize = AtomicUsize::new(0);

/// The problems of property 15 for the record folders of a cache folder: for each two folders
/// of one name (two trees), the compare and the text tests of the records with the facts of the
/// index give the results of the records of the full read.
fn index_problems(cache: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    INDEX_FOLDERS.fetch_add(record_folders(cache).values().map(Vec::len).sum(), Ordering::SeqCst);
    for (name, folders) in record_folders(cache) {
        let mut sides = Vec::new();
        for folder in &folders {
            match (
                semilla_normal::read_records(folder).map_err(|error| error.to_string()),
                index_records(folder),
            ) {
                (Ok(full), Ok(indexed)) => {
                    if full != indexed {
                        problems.push(format!("{name}: the records of the index are not the records of the full read"));
                    }
                    sides.push((full, indexed));
                }
                (Err(error), _) | (_, Err(error)) => problems.push(format!("{name}: a record folder does not read: {error}")),
            }
        }
        for (a, (old_full, old_index)) in sides.iter().enumerate() {
            for (b, (new_full, new_index)) in sides.iter().enumerate() {
                if a == b {
                    continue;
                }
                let levels = |records: &Vec<semilla_normal::BodyRecord>| semilla_normal::group_levels(records.iter().cloned());
                let (old_full_levels, new_full_levels) = (levels(old_full), levels(new_full));
                let suggested = equal_bodies(old_full, new_full);
                INDEX_PAIRS.fetch_add(1, Ordering::SeqCst);
                for renames in [BTreeMap::new(), suggested] {
                    let full = semilla_normal::compare(&old_full_levels, &new_full_levels, &renames);
                    let by_index = semilla_normal::compare(&levels(old_index), &levels(new_index), &renames);
                    if full != by_index {
                        problems.push(format!(
                            "{name}: the compare with the index is not the compare of the full read ({} renames)",
                            renames.len()
                        ));
                    }
                    let pairs: Vec<(String, String)> = renames.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
                    // The records of a name pair by the target without its hash: the hash can
                    // differ in the two trees.
                    let new_by_key: BTreeMap<(&str, &str), &semilla_normal::BodyRecord> = new_index
                        .iter()
                        .map(|record| ((record.name.as_str(), semilla_normal::target_stem(&record.target)), record))
                        .collect();
                    for old in old_index {
                        let Some(new) = new_by_key.get(&(old.name.as_str(), semilla_normal::target_stem(&old.target))) else {
                            continue;
                        };
                        if semilla_normal::same_text(old, new) != (old.text == new.text) {
                            problems.push(format!("{name}: `same_text` of the index is not the text compare for {}", old.name));
                        }
                        if semilla_normal::same_after_renames(old, new, &pairs) != (semilla_normal::paths::rename(&old.text, &pairs) == new.text) {
                            problems.push(format!(
                                "{name}: the renamed text test of the index is not the text compare for {}",
                                old.name
                            ));
                        }
                    }
                }
            }
        }
    }
    problems
}

thread_local! {
    /// [R91.7-1] True while the runner runs a command with the timing lines on.
    static TIMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// [R106.11-1] True while the runner runs a command of property 20 (no background worker).
    static NO_WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The count of the checks of property 15 (R89.6-1): the compares of a stored path and a full
/// path.
static STORED_CHECKS: AtomicUsize = AtomicUsize::new(0);

/// [R89.6-1] The problems of property 15 for one case: the output of a check with the stored
/// phase results is the output of a check with no database (the full path).
fn stored_path_problems(work: &mut Work, first: &Path, second: &Path, step: &Run, options: &[String]) -> Result<Vec<String>, String> {
    let (stored, full) = match step.code {
        0 => {
            // `verify` checks each stored step again (`status` can show a stored result).
            let args = ["verify".to_string()];
            let stored = work.semilla(first, &args)?;
            // The second copy with no database: each phase result is computed.
            for entry in std::fs::read_dir(second.join("cache")).map_err(|error| error.to_string())?.flatten() {
                let _ = std::fs::remove_dir_all(entry.path().join("store"));
            }
            // [R91.7-1] The timing lines of this run count the constructions of the opaque
            // inputs (stderr only: the compare reads stdout). A command with an empty database
            // takes no construction from the store: a construction that the command wrote in a
            // slot is for other answers of the rule (else the construction in memory serves).
            let full = work.semilla_timed(second, &args)?;
            EMPTY_CHECKS.fetch_add(1, Ordering::SeqCst);
            if let Some(count) = work_count(&full.stderr, "opaque inputs from the store").filter(|count| *count > 0) {
                work.fail("empty_store", format!("`verify` with an empty database took {count} construction(s) of the opaque inputs from the store: a construction for other answers of the rule"));
            }
            // The compare reads stdout only.
            (stored, full)
        }
        1 => (work.step(first, options)?, step.clone()),
        _ => return Ok(Vec::new()),
    };
    STORED_CHECKS.fetch_add(1, Ordering::SeqCst);
    Ok(if stored.stdout == full.stdout {
        Vec::new()
    } else {
        vec![format!(
            "the check with the stored results is different:\n{}",
            difference(&full.text(), &stored.text())
        )]
    })
}

/// [R91.7-1] The count of the commands with an empty database that the runner checked.
static EMPTY_CHECKS: AtomicUsize = AtomicUsize::new(0);

/// [R91.7-1] The value of a count of the line of the new work of a command (R88.6-1), summed
/// over the lines of stderr. `None`: no such line.
fn work_count(stderr: &str, name: &str) -> Option<u64> {
    let mut found = None;
    for line in stderr
        .lines()
        .filter_map(|line| line.strip_prefix("[timing] count of the new work of the command ("))
    {
        for part in line.trim_end_matches(')').split(", ") {
            if let Some((count, rest)) = part.split_once(' ')
                && rest == name
            {
                *found.get_or_insert(0) += count.parse::<u64>().unwrap_or(0);
            }
        }
    }
    found
}

/// The count of the checks of property 15, part 3 (R91.3-1): the files whose syntax data
/// came from the store, and the steps after a step.
static ITEM_FILES: AtomicUsize = AtomicUsize::new(0);
static NEXT_STEPS: AtomicUsize = AtomicUsize::new(0);

/// [R91.3-1] A store of the parts of the files in memory (the test has no database).
#[derive(Default)]
struct MemoryFiles {
    parts: std::cell::RefCell<BTreeMap<(String, String), Vec<u8>>>,
    from_store: std::cell::Cell<usize>,
}

impl semilla_syntax::load::FileSyntaxStore for MemoryFiles {
    fn get(&self, context: &str, text: &str) -> Option<Vec<u8>> {
        self.parts.borrow().get(&(context.to_string(), text.to_string())).cloned()
    }
    fn put(&self, context: &str, text: &str, bytes: Vec<u8>) {
        self.parts.borrow_mut().insert((context.to_string(), text.to_string()), bytes);
    }
    fn count(&self, from_store: bool) {
        if from_store {
            self.from_store.set(self.from_store.get() + 1);
        }
    }
}

/// [R91.3-1] The problems of property 15, part 3, for the syntax data of the files: the old
/// tree, then the new tree (and the tree of the step after the step), each with the store of
/// the parts of the trees before it, give the stored form of a full load of each tree.
fn stored_item_problems(case: &Case) -> Vec<String> {
    let mut trees = vec![("old", case.old.clone()), ("new", case.new.clone())];
    if !case.next.is_empty() {
        let mut next = case.new.clone();
        next.extend(case.next.clone());
        trees.push(("next", next));
    }
    let store = MemoryFiles::default();
    let mut problems = Vec::new();
    for (name, files) in trees {
        let Ok(dir) = tempfile::Builder::new().prefix("semilla-items-").tempdir() else {
            continue;
        };
        for (path, bytes) in &files {
            let full = dir.path().join(path);
            if std::fs::create_dir_all(full.parent().unwrap())
                .and_then(|()| std::fs::write(&full, bytes))
                .is_err()
            {
                return vec![format!("the file `{path}` of the {name} tree cannot be written")];
            }
        }
        let before = store.from_store.get();
        let stored = semilla_syntax::Workspace::load_for_tests_with(dir.path(), Some(&store));
        ITEM_FILES.fetch_add(store.from_store.get() - before, Ordering::SeqCst);
        let full = semilla_syntax::Workspace::load_for_tests(dir.path());
        match (stored, full) {
            (Ok(stored), Ok(full)) => {
                if semilla_syntax::stored::encode(&stored) != semilla_syntax::stored::encode(&full) {
                    problems.push(format!(
                        "the syntax data of the {name} tree with the parts of the store is not the syntax data of a full load"
                    ));
                }
            }
            (Err(_), Err(_)) => {}
            (stored, full) => problems.push(format!(
                "the load of the {name} tree with the store ({}) and the full load ({}) do not agree",
                stored.is_ok(),
                full.is_ok()
            )),
        }
    }
    problems
}

/// [R91.3-1] The problems of the step after the step of a case: the step after the step of the
/// case in one copy (its database has each stored result of the step before) gives the output
/// of the same step in a copy with no database.
fn next_step_problems(work: &mut Work, case: &Case) -> Result<Vec<String>, String> {
    let write = |folder: &Path| -> Result<(), String> {
        for (path, bytes) in &case.next {
            let full = folder.join("repo").join(path);
            std::fs::create_dir_all(full.parent().unwrap())
                .and_then(|()| std::fs::write(&full, bytes))
                .map_err(|error| format!("the file `{path}`: {error}"))?;
        }
        Ok(())
    };
    // The full path: the step of the case in a new copy, then no database, then the next step.
    let other = work.copy("n")?;
    work.step(&other, &case.options)?;
    for entry in std::fs::read_dir(other.join("cache")).map_err(|error| error.to_string())?.flatten() {
        let _ = std::fs::remove_dir_all(entry.path().join("store"));
    }
    write(&other)?;
    let full = work.step(&other, &[])?;
    // The stored path: the step of the case and the next step in one copy.
    let kept = work.copy("m")?;
    work.step(&kept, &case.options)?;
    write(&kept)?;
    let stored = work.step(&kept, &[])?;
    NEXT_STEPS.fetch_add(1, Ordering::SeqCst);
    let mut problems = if stored.stdout == full.stdout {
        Vec::new()
    } else {
        vec![format!(
            "the step after the step with the stored results is different:\n{}",
            difference(&full.text(), &stored.text())
        )]
    };
    // [R93.3-2] The records of the stored path (the pointers of the driver and the body records
    // of the store) are the records of the full path (a store with no body record).
    problems.extend(record_problems(&kept, &other));
    Ok(problems)
}

/// [R93.3-2] The count of the record files that the property of the body records compared.
static RECORD_FILES: AtomicUsize = AtomicUsize::new(0);

/// [R93.3-2] The record files of the records folders of a copy: the path from the folder of
/// the trees, and the text with each word of `unique` masked.
fn record_files(copy: &Path) -> BTreeMap<String, String> {
    fn walk(folder: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && depth < 7 {
                walk(&path, depth + 1, out);
            } else if path.extension().is_some_and(|extension| extension == "jsonl") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&copy.join("cache"), 0, &mut files);
    let mut out = BTreeMap::new();
    for file in files {
        let parts: Vec<String> = file.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
        let Some(at) = parts.iter().position(|part| part == "mir") else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let masked: String = text
            .split("unknown_")
            .enumerate()
            .map(|(index, part)| {
                if index == 0 {
                    part.to_string()
                } else {
                    format!(
                        "unknown_{}",
                        part.split_once('#').map_or_else(
                            || part.to_string(),
                            |(word, rest)| format!("{word}#{}", rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.'))
                        )
                    )
                }
            })
            .collect();
        out.insert(parts[at + 1..].join("/"), masked);
    }
    out
}

/// [R93.3-2] The problems of the property of the body records: each record file of `stored`
/// equals the record file of `full`.
fn record_problems(stored: &Path, full: &Path) -> Vec<String> {
    let (stored, full) = (record_files(stored), record_files(full));
    let mut problems = Vec::new();
    for (path, text) in &stored {
        RECORD_FILES.fetch_add(1, Ordering::SeqCst);
        match full.get(path) {
            Some(other) if other == text => {}
            Some(_) => problems.push(format!("the record file `{path}` of the stored path is different from the full path")),
            None => problems.push(format!("the record file `{path}` is only in the stored path")),
        }
    }
    problems
}

/// The work of one case: the folder, and the results of the checks.
struct Work {
    folder: PathBuf,
    /// The failed checks: the name and the message.
    failed: Vec<(&'static str, String)>,
    runs: usize,
}

impl Work {
    /// The checks `must_match` and `must_not_match` of a case on an output.
    fn patterns(&mut self, case: &Case, output: &str) -> Result<(), String> {
        for (check, patterns, want) in [("must_match", &case.must_match, true), ("must_not_match", &case.must_not_match, false)] {
            for pattern in patterns {
                if Pattern::new(pattern)?.finds(output) != want {
                    self.fail(
                        check,
                        format!("the output {} `{pattern}`", if want { "has no match of" } else { "has a match of" }),
                    );
                }
            }
        }
        Ok(())
    }

    fn fail(&mut self, check: &'static str, message: String) {
        self.failed.push((check, message));
    }

    /// A new copy of the repository of the case, with its own cache folder.
    fn copy(&mut self, name: &str) -> Result<PathBuf, String> {
        let folder = self.folder.join(name);
        copy_dir(&self.folder.join("template"), &folder.join("repo")).map_err(|error| format!("the copy of the repository: {error}"))?;
        Ok(folder)
    }

    fn semilla(&mut self, folder: &Path, args: &[String]) -> Result<Run, String> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
        command.current_dir(folder.join("repo")).args(args);
        // Design 85 (C6): `SEMILLA_CASES_CONFIGURATION=full` gives each command of a check the
        // option `--configuration full`, so the run has the full list of design 8.12. A
        // variable of the runner only: the product has no variable for the list.
        if let Ok(list) = std::env::var("SEMILLA_CASES_CONFIGURATION")
            && !list.is_empty()
            && args
                .first()
                .is_some_and(|name| ["step", "tag", "status", "review", "verify", "expand", "ui", "load"].contains(&name.as_str()))
        {
            command.arg("--configuration").arg(list);
        }
        // One mode (design 83): each step builds the two trees, has their MIR, and runs the
        // build check. A removed variable of the mode in the environment of the test would be an
        // error, so the runner removes it.
        command
            .env_remove("SEMILLA_MIR_DRIVER")
            .env_remove("SEMILLA_COMPILED")
            .env_remove("SEMILLA_NO_CHECK")
            .env_remove("SEMILLA_OWN_LINE_DIFF");
        command.env("SEMILLA_CACHE_DIR", folder.join("cache"));
        if TIMED.with(std::cell::Cell::get) {
            command.env("SEMILLA_TIMING", "1");
        } else {
            command.env_remove("SEMILLA_TIMING");
        }
        if NO_WORKER.with(std::cell::Cell::get) {
            command.env("SEMILLA_NO_WORKER", "1");
        }
        git_env(&mut command);
        let output = command.output().map_err(|error| format!("semilla does not start: {error}"))?;
        self.runs += 1;
        let text = |bytes: &[u8]| normal(&String::from_utf8_lossy(bytes), folder);
        Ok(Run {
            code: output.status.code().unwrap_or(-1),
            stdout: text(&output.stdout),
            stderr: text(&output.stderr),
        })
    }

    /// [`Work::semilla`] with the timing lines on (stderr only).
    fn semilla_timed(&mut self, folder: &Path, args: &[String]) -> Result<Run, String> {
        TIMED.with(|timed| timed.set(true));
        let run = self.semilla(folder, args);
        TIMED.with(|timed| timed.set(false));
        run
    }

    fn step(&mut self, folder: &Path, more: &[String]) -> Result<Run, String> {
        let mut args = vec!["step".to_string(), "the change".to_string()];
        args.extend(more.iter().cloned());
        self.semilla(folder, &args)
    }
}

/// The path of the tree intent file of a step (design 137).
const TREE_INTENT: &str = ".semilla/intent/step.intent";

/// [R137-6] The rest of a case with a tree intent file: the same result in a second run, the
/// step after the step (the side `next`) in the expected text, and each command of the case.
/// `semilla status` works after an accepted step. [R138-8] Each reader of an accepted step prints
/// no typed statement (see `casetree`).
fn tree_case(work: &mut Work, case: &Case, (first, step): (&Path, &Run), mut text: String) -> Result<Outcome, String> {
    let second = work.copy("b")?;
    let again = work.step(&second, &case.options)?;
    if again != *step {
        work.fail(
            "same_result",
            format!("the second run is different:\n{}", difference(&step.text(), &again.text())),
        );
    }
    // Property 15, part 3 (R91.3-1): the result of each item from the store equals the result
    // of the full computation. The syntax data of each file of the new tree, with the parts of
    // the files of the old tree in the store, is the syntax data of a full load; a case with a
    // step after its step gives the output of that step with no database.
    for problem in stored_item_problems(case) {
        work.fail("stored_items", problem);
    }
    if !case.next.is_empty() && step.code == 0 {
        for problem in next_step_problems(work, case)? {
            work.fail("next_step", problem);
        }
    }
    // Property 15 (R89.6-1) on an accepted step: `verify` reads the first copy before the step
    // after the step changes it.
    if step.code == 0 {
        stored_path(work, (first, &second), step, case)?;
    }
    if step.code == 0 {
        NO_WORKER.with(|flag| flag.set(true));
        let status = work.semilla(first, &["status".to_string()]);
        NO_WORKER.with(|flag| flag.set(false));
        let status = status?;
        if status.code != 0 {
            work.fail("reader", format!("`semilla status` after the step fails:\n{}", status.text()));
        }
        let output = step.all();
        let mut tree = casetree::TreeCase {
            work: &mut *work,
            first,
            step: &output,
        };
        let problems = tree.reader_problems()?;
        for problem in problems.typed {
            work.fail("typed_reader", problem);
        }
        for problem in problems.review {
            work.fail("review_lines", problem);
        }
        for problem in problems.graph {
            work.fail("graph_lines", problem);
        }
    }
    if !case.next.is_empty() && step.code == 0 {
        case.next.iter().try_for_each(|(path, bytes)| {
            let full = first.join("repo").join(path);
            std::fs::create_dir_all(full.parent().unwrap())
                .and_then(|()| std::fs::write(&full, bytes))
                .map_err(|error| format!("the file `{path}`: {error}"))
        })?;
        let _ = write!(text, "=== next step\n{}", work.step(first, &[])?.text());
    }
    let mut output = step.all();
    case.commands.iter().try_for_each(|command| -> Result<(), String> {
        let args: Vec<String> = command.split_whitespace().map(str::to_string).collect();
        let run = work.semilla(first, &args)?;
        output.push_str(&run.all());
        let _ = write!(text, "=== command semilla {command}\n{}", run.text());
        Ok(())
    })?;
    // Property 15 (R89.6-1) on a rejected step: the step runs again in the first copy, so the
    // run comes after each command that reads the first copy.
    if step.code != 0 {
        stored_path(work, (first, &second), step, case)?;
    }
    work.patterns(case, &output)?;
    Ok(Outcome {
        failed: std::mem::take(&mut work.failed),
        text,
        runs: work.runs,
    })
}

/// Property 15 (R89.6-1): the stored path equals the full path. A check that takes the phase
/// results of design 89 from the store gives the output of a check that computes each of them.
/// An accepted step: `verify` in the first copy (its store has the results of the step) and in
/// the second copy with no database. A rejected step: the step again in the first copy, and the
/// first step (a new cache).
fn stored_path(work: &mut Work, (first, second): (&Path, &Path), step: &Run, case: &Case) -> Result<(), String> {
    for problem in stored_path_problems(work, first, second, step, &case.options)? {
        work.fail("stored_path", problem);
    }
    Ok(())
}

/// The result of the checks of one case.
struct Outcome {
    /// The failed checks: the name and the message.
    failed: Vec<(&'static str, String)>,
    /// The result of the step, for the compare with the expected text.
    text: String,
    /// The count of the runs of the binary.
    runs: usize,
}

fn check(case: &Case) -> Result<Outcome, String> {
    let temp = tempfile::Builder::new()
        .prefix("semilla-case-")
        .tempdir()
        .map_err(|error| format!("no temporary folder: {error}"))?;
    let mut work = Work {
        folder: temp.path().to_path_buf(),
        failed: Vec::new(),
        runs: 0,
    };
    // The old tree is the commit. The new tree is the working tree.
    let template = work.folder.join("template");
    let put = |files: &BTreeMap<String, Vec<u8>>| -> Result<(), String> {
        for (path, bytes) in files {
            let full = template.join(path);
            std::fs::create_dir_all(full.parent().unwrap())
                .and_then(|()| std::fs::write(&full, bytes))
                .map_err(|error| format!("the file `{path}`: {error}"))?;
        }
        Ok(())
    };
    std::fs::create_dir_all(&template).map_err(|error| error.to_string())?;
    put(&case.old)?;
    git(&template, &["init", "-q", "-b", "main"])?;
    git(&template, &["add", "-A"])?;
    git(&template, &["commit", "-q", "--allow-empty", "-m", "the old tree"])?;
    for path in case.old.keys().filter(|path| !case.new.contains_key(*path)) {
        std::fs::remove_file(template.join(path)).map_err(|error| format!("the file `{path}`: {error}"))?;
    }
    put(&case.new)?;

    // The step of the case. Its result is the expected text.
    let first = work.copy("a")?;
    let step = work.step(&first, &case.options)?;
    // Property 15 (R88.2-1, R88.3-1, R88.3-2): on the record folders of the step, the compare
    // with the facts of the index gives the result of the compare with a decode of each record.
    for problem in index_problems(&first.join("cache")) {
        work.fail("index", problem);
    }
    // The checks of the case.
    if case.exit.is_some_and(|exit| exit != step.code) {
        work.fail("exit", format!("the exit code is {}, the case wants {}", step.code, case.exit.unwrap()));
    }
    let text = step.text();
    tree_case(&mut work, case, (&first, &step), text)
}

fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases")
}

fn load_cases() -> Vec<Case> {
    let root = cases_dir();
    let mut cases = Vec::new();
    let mut groups: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    groups.sort();
    for group in groups {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&group)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "case"))
            .collect();
        files.sort();
        for file in files {
            let id = format!(
                "{}/{}",
                group.file_name().unwrap().to_string_lossy(),
                file.file_stem().unwrap().to_string_lossy()
            );
            let text = std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
            cases.push(Case::parse(&id, &file, &text).unwrap_or_else(|error| panic!("{}: {error}", file.display())));
        }
    }
    cases
}

/// The runner of the case set (design 57.3, 57.4).
// rule+ R62.3-1
// rule+ R44.1-1 R51.3-4 R55-1 R55.2-1 R55.3-4 R55.4-1 R55.4-3 R55.8-1 R57.4-1 R57.4-2 R57.4-3 R57.4-4 R60.4-6
// rule- R57.4-2
// rule+ R87.6-1
// rule+ R88.7-1
// rule+ R89.6-1
// rule+ R91.3-1 R91.7-1
#[test]
fn each_case_gives_its_expected_text_and_keeps_the_properties() {
    let start = std::time::Instant::now();
    let filter = std::env::var("SEMILLA_CASES").ok();
    let write = std::env::var("SEMILLA_CASES_WRITE").is_ok_and(|value| !value.is_empty() && value != "0");
    let all = load_cases();
    assert!(
        all.len() >= 354,
        "the case set has {} cases; it had 354 at its start (design 57.3)",
        all.len()
    );
    let cases: Vec<&Case> = all
        .iter()
        .filter(|case| filter.as_ref().is_none_or(|filter| filter.split(',').any(|part| case.id.contains(part))))
        .collect();
    let (results, threads) = run_cases(&cases);
    let mut problems: Vec<String> = Vec::new();
    let (mut written, mut known_count, mut runs) = (0, 0, 0);
    for (index, result) in results {
        let case = cases[index];
        let Outcome {
            mut failed,
            text,
            runs: count,
        } = match result {
            Ok(result) => result,
            Err(error) => {
                problems.push(format!("{}: the runner cannot run the case: {error}", case.id));
                continue;
            }
        };
        runs += count;
        written += usize::from(compare_expected(case, &text, write, &mut failed));
        for (check, cause) in &case.known {
            if failed.iter().any(|(name, _)| name == check) {
                known_count += 1;
            } else {
                problems.push(format!(
                    "{}: the known failure `{check}` ({cause}) passes now: remove the line `known_failure` from the case",
                    case.id
                ));
            }
        }
        for (check, message) in failed {
            if !case.known.iter().any(|(name, _)| name == check) {
                problems.push(format!("{} [{check}]: {message}", case.id));
            }
        }
    }
    println!(
        "case set: {} case(s), {runs} run(s) of semilla, {known_count} known failure(s), {written} expected text(s) written, {threads} thread(s), {:.1} s",
        cases.len(),
        start.elapsed().as_secs_f64()
    );
    print_property_counts();
    assert!(
        problems.is_empty(),
        "{} problem(s) in the case set:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// The result of the case with an index in the list of the selected cases.
type CaseResult = (usize, Result<Outcome, String>);

/// Runs the cases on one thread for each CPU. The results have the order of `cases`.
fn run_cases(cases: &[&Case]) -> (Vec<CaseResult>, usize) {
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<CaseResult>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            // The matcher of the patterns calls itself once for each character that a `.*`
            // takes, so a pattern over a long output needs a large stack (batch 11b: one more
            // line of the output was past the default size of 2 MB).
            let worker = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, || {
                loop {
                    let index = next.fetch_add(1, Ordering::SeqCst);
                    let Some(case) = cases.get(index) else { break };
                    let result = check(case);
                    results.lock().unwrap().push((index, result));
                }
            });
            worker.expect("a thread of the case runner starts");
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(index, _)| *index);
    (results, threads)
}

/// Compares the result `text` of a case with its expected text. With `write`, the expected
/// text becomes `text`, and the result is true. Else a difference is a failed check.
fn compare_expected(case: &Case, text: &str, write: bool, failed: &mut Vec<(&'static str, String)>) -> bool {
    if case.expected.as_deref() == Some(text) {
        return false;
    }
    if write {
        std::fs::write(&case.file, format!("{}=== expected\n{text}", case.head)).unwrap();
        return true;
    }
    match &case.expected {
        Some(expected) => failed.push((
            "expected",
            format!(
                "the result is not the expected text (`-` expected, `+` now):\n{}",
                difference(expected, text)
            ),
        )),
        None => failed.push((
            "expected",
            "the case has no expected text; run the test with `SEMILLA_CASES_WRITE=1` and review the text".to_string(),
        )),
    }
    false
}

/// Prints the counts of the checks of property 15 that a case can skip.
fn print_property_counts() {
    println!(
        "property 15 (the index): {} record folder(s), {} pair(s) of folders",
        INDEX_FOLDERS.load(Ordering::SeqCst),
        INDEX_PAIRS.load(Ordering::SeqCst)
    );
    println!(
        "property 15 (the stored path, R89.6-1): {} compare(s) of a stored path and a full path",
        STORED_CHECKS.load(Ordering::SeqCst)
    );
    println!(
        "property 15 (the stored items, R91.3-1): {} file(s) from the store, {} step(s) after a step",
        ITEM_FILES.load(Ordering::SeqCst),
        NEXT_STEPS.load(Ordering::SeqCst)
    );
    println!(
        "property 15 (an empty database, R91.7-1): {} command(s) with an empty database",
        EMPTY_CHECKS.load(Ordering::SeqCst)
    );
    println!(
        "property 15 (the body records, R93.3-2): {} record file(s) of a step after a step",
        RECORD_FILES.load(Ordering::SeqCst)
    );
}

#[test]
fn the_pattern_matcher_knows_the_forms_of_the_cases() {
    let finds = |pattern: &str, text: &str| Pattern::new(pattern).unwrap().finds(text);
    assert!(finds("not stated: [1-9]", "  not stated: 3 item(s)") && !finds("not stated: [1-9]", "  not stated: 0 item(s)"));
    assert!(
        finds("(Rest|Idle).*Busy|Busy", "x Busy") && finds("(Rest|Idle).*Busy|Busy", "Rest to Busy") && !finds("(Rest|Idle).*Busy", "Rest\nBusy")
    );
    assert!(finds(r"\$\w+\.total => \$\w+\.sum\(\)", "rewrite $a.total => $b.sum()") && !finds(r"\$\w+\.total", "$.total"));
    assert!(finds("(?i)behavior", "the Behavior") && !finds("behavior", "the Behavior"));
    assert!(finds(r"(?m)^\s*-\s+self\.0\[index\] = 0;", "a\n  -   self.0[index] = 0;") && !finds(r"^\s*-\s+self", "a\n  - self"));
    assert!(finds("a{2,3}$", "caa") && !finds("a{2,3}$", "ca") && finds("[^a-c]x", "dx") && !finds("[^a-c]x", "bx") && finds("ab?c+", "acc"));
    for unknown in ["a*?", r"\bword", "(?=a)", "(a", "a)", "[a"] {
        assert!(Pattern::new(unknown).is_err(), "`{unknown}` is not a known form");
    }
}

#[test]
fn a_case_file_gives_the_two_trees_and_the_checks() {
    let text = "note: a note\noption: --configuration=full\nexit: 1\nmust_match: x+\nknown_failure: must_match: the cause\n=== both Cargo.toml\n[package]\n=== old a.rs\n=== old b.rs (no line end at the end)\nfn b() {}\n=== new a.rs (each line ends with CR LF)\nfn a() {}\n\n=== new c.bin (base64)\n/wA=\n=== new .semilla/intent/step.intent\nstep \"s\" {}\n=== expected\nexit: 1\n=== old not a section\n";
    let case = Case::parse("g/n", Path::new("n.case"), text).unwrap();
    assert_eq!(case.options, ["--configuration=full"]);
    assert_eq!((case.exit, case.must_match.len()), (Some(1), 1));
    assert_eq!(case.known, [("must_match".to_string(), "the cause".to_string())]);
    assert_eq!(
        case.old.iter().map(|(path, bytes)| (path.as_str(), bytes.as_slice())).collect::<Vec<_>>(),
        [("Cargo.toml", &b"[package]\n"[..]), ("a.rs", &b""[..]), ("b.rs", &b"fn b() {}"[..])]
    );
    assert_eq!(
        case.new.iter().map(|(path, bytes)| (path.as_str(), bytes.as_slice())).collect::<Vec<_>>(),
        [
            (".semilla/intent/step.intent", &b"step \"s\" {}\n"[..]),
            ("Cargo.toml", &b"[package]\n"[..]),
            ("a.rs", &b"fn a() {}\r\n\r\n"[..]),
            ("c.bin", &b"\xff\x00"[..])
        ]
    );
    assert_eq!(case.expected.as_deref(), Some("exit: 1\n=== old not a section\n"));
    // A line that the runner does not know is an error: a wrong key never turns a check off.
    for bad in [
        "exits: 1\n=== old a.rs\n",
        "known_failure: must_match\n=== old a.rs\n",
        "known_failure: speed: slow\n=== old a.rs\n",
        "=== left a.rs\n",
        "=== old a.rs\n=== old a.rs\n",
        "note: no file\n",
        "=== old a.rs\n=== new a.rs\nfn a() {}\n",
    ] {
        assert!(Case::parse("g/n", Path::new("n.case"), bad).is_err(), "{bad:?}");
    }
}
