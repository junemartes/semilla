//! The case set (design 57.3) and the properties of each case (design 57.4).
//!
//! Each file `tests/cases/GROUP/NAME.case` is one small change: the files of the old tree, the
//! files of the new tree, the options of `semilla step`, the checks of the case, and the
//! expected text of the step. The runner makes the two trees, runs the step (one mode, design
//! 83: the build, the MIR, and the build check), and compares the full result with the expected
//! text. Then it checks the
//! properties that hold for each change: the cover, no empty change, the same result each
//! time, the tags, the facts of the agent, the reader, the comments with no edit, and the map
//! of the AST pass (each changed node in exactly one entry, R79.1-1).
//!
//! `SEMILLA_CASES_WRITE=1` writes the expected texts again. `SEMILLA_CASES=TEXT` runs only the
//! cases whose name `GROUP/NAME` has the text.

use std::collections::{BTreeMap, BTreeSet};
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
    "same_facts",
    "cover",
    "empty_change",
    "same_result",
    "tags",
    "agent_facts",
    "reader",
    "comments",
    "equivalence",
    "after_commit",
    "full_text",
    "ast_map",
    "templates",
    "control_map",
    "pass_b_off",
    "compiled_level",
];

/// A spotlight line of `semilla step` with no reason, in the form of a tag after the commit
/// (design 62): `! spotlight…: TEXT; it needs a reason: --reason '…'` gives
/// `! spotlight…: TEXT; open: no reason given`. Each other line stays.
fn open_spotlight(line: &str) -> String {
    let trimmed = line.trim_start();
    let mark = "! spotlight";
    match (trimmed.strip_prefix(mark), line.rfind("; it needs a reason: --reason ")) {
        (Some(_), Some(at)) => format!(
            "{}! spotlight{}; open: no reason given",
            &line[..line.len() - trimmed.len()],
            &line[line.len() - trimmed.len() + mark.len()..at]
        ),
        _ => line.to_string(),
    }
}

/// The line diff command of design 55.8. The test has its own copy of the options: it does not
/// read them from the product.
const LINE_DIFF: &[&str] = &[
    "diff",
    "-U0",
    "--inter-hunk-context=0",
    "--diff-algorithm=myers",
    "--indent-heuristic",
    "--no-renames",
    "--no-ext-diff",
    "--no-textconv",
    "--no-relative",
    "--text",
    "--no-color",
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
    /// The texts of the facts whose edit changes the outcome (design 61, property 10): such a
    /// fact never gets "equivalent".
    different: Vec<String>,
    same_facts: bool,
    /// [R90.7-3] The line `refactor: yes`: the step is a pure refactor, so its map has zero
    /// real edits.
    refactor: bool,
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
            different: Vec::new(),
            same_facts: false,
            refactor: false,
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
                    "different" => case.different.push(value.to_string()),
                    "same_facts_as_no_option" if value == "yes" => case.same_facts = true,
                    "refactor" if value == "yes" => case.refactor = true,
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
        if case.old.is_empty() && case.new.is_empty() {
            return Err("the case has no file".into());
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

    /// The final text of the run. [R106.30-1] The map of pass A that `--early-map` prints on the
    /// error output before the build is not final, so no property reads it.
    fn all(&self) -> String {
        let early = self
            .stderr
            .split_once("pass A: the map;")
            .and_then(|(before, rest)| Some((before, rest.split_once("pass A: end of the map\n")?.1)));
        match early {
            Some((before, after)) => format!("{}{before}{after}", self.stdout),
            None => format!("{}{}", self.stdout, self.stderr),
        }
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

/// One line of a file: the file, true for the old tree, and the line number.
type Line = (String, bool, usize);

/// The lines of a list of positions: `a.rs:3-5, a.rs:-9, b.rs:1` (design 55.2).
fn position_lines(list: &str) -> Result<Vec<Line>, String> {
    let mut out = Vec::new();
    for position in list.split(", ") {
        let (file, range) = position.rsplit_once(':').ok_or(format!("the position `{position}` has no line"))?;
        let (old, range) = range.strip_prefix('-').map_or((false, range), |range| (true, range));
        let (start, end) = range.split_once('-').unwrap_or((range, range));
        let number = |text: &str| text.parse::<usize>().map_err(|_| format!("the position `{position}` has no line number"));
        out.extend((number(start)?..=number(end)?).map(|line| (file.to_string(), old, line)));
    }
    Ok(out)
}

/// A block of an output: a line and the lines below it with a larger indent.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Block {
    head: String,
    subs: Vec<String>,
}

fn blocks(text: &str, starts: &dyn Fn(&str) -> bool) -> Vec<Block> {
    let indent = |line: &str| line.chars().take_while(|c| *c == ' ').count();
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if starts(line.trim_start()) {
            let subs = lines[index + 1..]
                .iter()
                .take_while(|sub| !sub.trim().is_empty() && indent(sub) > indent(line))
                .map(|sub| sub.trim().to_string())
                .collect();
            out.push(Block {
                head: line.trim().to_string(),
                subs,
            });
        }
    }
    out
}

/// Property 10 (design 61, R61.4-6): each fact whose head has a text of `different` has an
/// `equivalence:` line, and its own result does not start with "equivalent".
fn equivalence_problems(output: &str, different: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    for text in different {
        let found: Vec<Block> = facts(output).into_iter().filter(|fact| fact.head.contains(text.as_str())).collect();
        if found.is_empty() {
            problems.push(format!("no fact has the text `{text}`"));
        }
        for fact in found {
            let lines: Vec<&String> = fact.subs.iter().filter(|sub| sub.starts_with("equivalence: ")).collect();
            if lines.is_empty() {
                problems.push(format!("the fact has no equivalence line: {}", fact.head));
            }
            for line in lines {
                let own = line.trim_start_matches("equivalence: ").split("; the body:").next().unwrap_or_default();
                if own.starts_with("equivalent") || own.split("; ").any(|part| part.starts_with('`') && part.contains(": equivalent")) {
                    problems.push(format!("the case marks the fact different, and it gets `{line}`: {}", fact.head));
                }
            }
        }
    }
    problems
}

/// Property 11 (design 61.10, R61.10-2): "equivalent" is a statement about the program. Each
/// line of the part `reached bodies:` is a result of the walk (`different through`,
/// `equivalent (proved after inlining`, `reached through`), a fold line, or a limit of the walk;
/// and a body of that part never has the result "equivalent (proved by equal MIR)" in the step
/// section (it has a changed callee).
fn reach_problems(output: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let lines: Vec<&str> = output.lines().collect();
    let Some(start) = lines.iter().position(|line| line.trim_start().starts_with("reached bodies: ")) else {
        return problems;
    };
    let indent = lines[start].len() - lines[start].trim_start().len();
    let mut reached: Vec<String> = Vec::new();
    for line in &lines[start + 1..] {
        let depth = line.len() - line.trim_start().len();
        if depth <= indent || line.trim().is_empty() {
            break;
        }
        let text = line.trim();
        if text.starts_with("chain: ") || text.starts_with("the walk stopped") {
            continue;
        }
        let result = text.split_once("): ").map(|(name, rest)| {
            reached.push(name.split(" (").next().unwrap_or_default().to_string());
            rest
        });
        let fold = text.contains(" bodies: ") && text.split(' ').next().is_some_and(|count| count.parse::<usize>().is_ok());
        let result = if fold {
            text.split_once(" bodies: ").map(|(_, rest)| rest)
        } else {
            result
        };
        let Some(result) = result else {
            problems.push(format!("a line of the reached bodies has no result: {text}"));
            continue;
        };
        let known = result.starts_with("different through ")
            || result.starts_with("reached through ")
            || (result.starts_with("equivalent") && result.contains("(proved after inlining "));
        if !known {
            problems.push(format!("a reached body has a result that is not a result of the walk: {text}"));
        }
    }
    for line in &lines[..start] {
        let text = line.trim();
        for name in &reached {
            if text.starts_with(&format!("{name} (")) && text.contains("equivalent (proved by equal MIR)") {
                problems.push(format!("a reached body has the result of an equal MIR text in the step section: {text}"));
            }
        }
    }
    problems
}

/// Property 23 (design 111, R111.3-1): an entry whose text is an addition, a removal, or a move
/// ("added …", "removed …", "deleted …", "moved …") and that has the line `guaranteed by Semilla`
/// is "syntax only": a guarantee of such an entry is only the guarantee of R106.4-1 for code with
/// no MIR element (a doc text, an import, a layout). A node with compiled code that is added,
/// removed, or moved is never a guarantee (R111.1-1, R111.2-1).
fn guarantee_problems(output: &str) -> Vec<String> {
    facts(output)
        .iter()
        .filter(|fact| fact.subs.iter().any(|sub| sub.starts_with("guaranteed by Semilla")))
        .filter_map(|fact| {
            let (head, text) = fact.head.strip_prefix("◆ ")?.split_once("): ")?;
            let changed = ["added ", "removed ", "deleted ", "moved "].iter().any(|word| text.starts_with(word));
            (changed && !head.contains(", syntax only ("))
                .then(|| format!("an addition, a removal, or a move with compiled code is a guarantee: {}", fact.head))
        })
        .collect()
}

/// Property 24 (design 111, R111.8-3): an entry with the label "equal MIR" or the guarantee
/// "same code" has no check line "MIR changes" and no graph line with a changed call target
/// that the check does not explain; a body in the list "equal MIR" of the changed bodies has no
/// line "MIR changes" and no changed call target in the list of the control flow.
fn equal_label_problems(output: &str) -> Vec<String> {
    let mut problems: Vec<String> = facts(output)
        .iter()
        .filter(|fact| fact.head.contains(", equal MIR)") || fact.subs.iter().any(|sub| sub == "guaranteed by Semilla: same code"))
        .filter(|fact| {
            fact.subs
                .iter()
                .any(|sub| changed_code_line(sub.strip_prefix("equivalence: ").or_else(|| sub.strip_prefix("graph: "))))
        })
        .map(|fact| format!("an entry with equal MIR has a line of changed code: {}", fact.head))
        .collect();
    let equal: BTreeSet<&str> = output
        .lines()
        .filter_map(|line| line.strip_prefix("    equal MIR: `")?.split_once('`').map(|(name, _)| name))
        .collect();
    let mut in_flow = false;
    for line in output.lines() {
        if line.starts_with("  control flow: ") && line.contains(" bod") {
            in_flow = true;
            continue;
        }
        in_flow = in_flow && line.starts_with("    ");
        let Some((name, rest)) = line.strip_prefix("    ").filter(|_| in_flow).and_then(|body| body.split_once(" (")) else {
            continue;
        };
        if equal.contains(name) && changed_code_line(rest.split_once("): ").map(|(_, text)| text)) {
            problems.push(format!("a body with equal MIR has a line of changed code: {line}"));
        }
    }
    problems
}

/// [R132-9] Property 26: each line that holds a printed statement (after `to confirm it:` or
/// `to explain it:`) has at most 500 characters (design 38.5), and the statement is whole: its
/// closing backquote is on the same line.
fn statement_line_problems(output: &str) -> Vec<String> {
    output
        .lines()
        .filter(|line| line.contains("to confirm it: `s.") || line.contains("to explain it: `s."))
        .filter(|line| {
            let whole = [line.split_once("to confirm it: `"), line.split_once("to explain it: `")]
                .into_iter()
                .flatten()
                .all(|(_, statement)| statement.contains(");`"));
            line.chars().count() > 500 || !whole
        })
        .map(|line| {
            format!(
                "a line of a statement has {} characters, or its statement is cut: {line}",
                line.chars().count()
            )
        })
        .collect()
}

/// Property 25 (design 123, R123-2, R123-3): the tag of an entry and the lines below it come
/// from one value. No entry has the tag "code equal" with a line that says that its compiled code
/// differs ("judgment: different", "equivalence: MIR changes", "differs under the name map"), and no entry has
/// the tag "code different" with the line "equivalence: equivalent (proved by equal MIR)". No
/// entry of code that no checked configuration compiles has the mark "syntax only". [R123-19] No
/// entry with a line of a changed doc test (its own text, or a line of the code of a macro call
/// that it owns: the record of rustdoc differs in the doc test) has the mark "syntax only".
/// [R128-14] No entry "type change" that an indirect line of the map check names as a possible
/// cause has the tag "code equal" or "no code": the body of that line uses the declaration, and
/// its compiled code differs.
fn tag_problems(output: &str) -> Vec<String> {
    let named = indirect_causes(output);
    facts(output)
        .iter()
        .filter_map(|fact| {
            let caused = fact.head.split(' ').nth(1).is_some_and(|id| named.contains(id))
                && fact.head.split(' ').skip(2).take(2).eq(["type", "change"])
                && (fact.head.contains(" · code equal]") || fact.head.contains(" · no code]"));
            let equal = fact.head.contains(" · code equal]")
                && fact.subs.iter().any(|sub| {
                    sub.contains("judgment: different") || sub.starts_with("equivalence: MIR changes") || sub.contains("differs under the name map")
                });
            let different = fact.head.contains(" · code different]")
                && fact
                    .subs
                    .iter()
                    .any(|sub| sub.starts_with("equivalence: equivalent (proved by equal MIR)"));
            let inactive = fact.head.contains(", syntax only (")
                && fact
                    .subs
                    .iter()
                    .any(|sub| sub.starts_with("note: no compare: no checked configuration compiles"));
            let doc_test = fact.head.contains(", syntax only (")
                && std::iter::once(&fact.head)
                    .chain(fact.subs.iter())
                    .any(|line| line.contains("doc test of `"));
            [
                (equal, "the tag \"code equal\" and a line of different compiled code"),
                (different, "the tag \"code different\" and the line of equal MIR"),
                (inactive, "the mark \"syntax only\" on code that no checked configuration compiles"),
                (doc_test, "the mark \"syntax only\" on an entry with a changed doc test"),
                (
                    caused,
                    "the tag \"code equal\" or \"no code\" on a type change that an indirect line names as a cause",
                ),
            ]
            .into_iter()
            .find(|(found, _)| *found)
            .map(|(_, what)| format!("{what}: {}", fact.head))
        })
        .collect()
}

/// [R128-14] The entries that an indirect line of the map check names as possible causes:
/// `indirect: `BODY` (PLACE): possible cause f1, f2 (WORDS)`.
fn indirect_causes(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter(|line| line.trim_start().starts_with("indirect: `"))
        .filter_map(|line| line.split_once("): possible cause ").map(|(_, rest)| rest))
        .flat_map(|rest| rest.split(" (").next().unwrap_or("").split(", ").map(str::to_string))
        .collect()
}

/// True for the text of a check or a graph line that says that the compiled code changes: "MIR
/// changes", or a changed call target that no check explains.
fn changed_code_line(text: Option<&str>) -> bool {
    text.is_some_and(|text| {
        text.starts_with("MIR changes")
            || text.ends_with("; MIR changes")
            || text.contains("changed call target") && !text.contains("no change after the check") && !text.contains("explained by")
    })
}

/// The facts of an output: each line `◆ fN KIND: TEXT [category]` with its sub lines.
fn facts(text: &str) -> Vec<Block> {
    blocks(text, &|line| line.starts_with("◆ "))
}

/// The entries of the gap list: the count line and each line `? …` with its sub lines.
fn gaps(text: &str) -> Vec<Block> {
    blocks(text, &|line| line.starts_with("? ") || line.starts_with("not stated:"))
}

/// The text of a fact with no number and no kind (`derived`, `stated`): `TEXT [category]`.
fn fact_text(head: &str) -> String {
    let rest = head.strip_prefix("◆ ").unwrap_or(head);
    let rest = rest.split_once(' ').map_or(rest, |(_, rest)| rest);
    // [R90.5-2] The mark "not stated" depends on the statements of the agent.
    let rest = rest.strip_suffix(" · not stated").unwrap_or(rest);
    // The source of the fact is in parentheses, and its text can have ": " too: the text of the
    // fact starts after the parenthesis that closes it.
    let close = rest.find(" (").map(|open| {
        rest.char_indices()
            .skip_while(|(at, _)| *at <= open)
            .scan(0i32, |depth, (at, c)| {
                *depth += match c {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                Some((at, *depth))
            })
            .find(|(_, depth)| *depth == 0)
            .map(|(at, _)| at + 1)
    });
    let rest = close.flatten().map_or(rest, |at| &rest[at..]);
    rest.split_once(": ").map_or(rest, |(_, text)| text).to_string()
}

/// The sub lines of a block without the lines that name a tag (design 55.3: "A gap line names
/// its tag"). Each other sub line stays.
fn no_tag_subs(block: &Block) -> Vec<String> {
    block
        .subs
        .iter()
        .filter(|sub| !sub.starts_with("tags: ") && !sub.starts_with("tag: ") && sub.as_str() != "not in a tag")
        .cloned()
        .collect()
}

/// The note below the first comment with no edit of an output (design 58.4).
const COMMENT_NOTE: &str = "note: Semilla does not check that a comment agrees with the code. A comment with no edit can be out of date.";

/// The mark of a comment with no edit (design 58.4), up to the position.
const NO_EDIT: &str = ", no edit in this step (";

/// One comment of a changed item below a fact line (design 58.6).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Comment {
    /// The first line, without the text.
    head: String,
    /// The lines of the text. `None` for a comment with an edit: its line names a fact.
    text: Option<Vec<String>>,
}

/// Splits the sub lines of a fact (design 58.6): each sub line that is not a line of a comment,
/// and the comments. The note of design 58.4 is in no list.
fn comment_subs(subs: &[String]) -> (Vec<String>, Vec<Comment>) {
    let is_head = |line: &str| {
        (line.starts_with("docs ") || line.starts_with("comment "))
            && (line.contains(NO_EDIT) || line.contains(" in this step: see f") || line.contains(", with no pair in the "))
    };
    let (mut other, mut comments) = (Vec::new(), Vec::new());
    let mut index = 0;
    while index < subs.len() {
        let line = &subs[index];
        index += 1;
        if line == COMMENT_NOTE {
            continue;
        }
        if !is_head(line) {
            other.push(line.clone());
        } else if let Some(head) = line.strip_suffix(':') {
            // A block: each line of the text has the mark `| `.
            let mut text = Vec::new();
            while let Some(next) = subs.get(index).filter(|next| *next == "|" || next.starts_with("| ")) {
                text.push(next.strip_prefix("| ").unwrap_or("").to_string());
                index += 1;
            }
            comments.push(Comment {
                head: head.to_string(),
                text: Some(text),
            });
        } else if let Some((head, text)) = line.split_once("): `").filter(|_| line.ends_with('`')) {
            comments.push(Comment {
                head: format!("{head})"),
                text: Some(vec![text[..text.len() - 1].to_string()]),
            });
        } else {
            comments.push(Comment {
                head: line.clone(),
                text: None,
            });
        }
    }
    (other, comments)
}

/// The comments of an output in a fixed order. A comment with an edit names its facts by their
/// texts, not by their numbers. The fact that a comment is below is not a part of the result:
/// a comment shows with the first fact of its item in the order of the output (design 58.6),
/// and a tag or a fact of the agent changes that order.
fn comments_of(output: &str) -> Vec<Comment> {
    let facts = facts(output);
    let texts: BTreeMap<&str, String> = facts
        .iter()
        .filter_map(|fact| Some((fact.head.strip_prefix("◆ ")?.split(' ').next()?, fact_text(&fact.head))))
        .collect();
    let mut out = Vec::new();
    for fact in &facts {
        for mut comment in comment_subs(&fact.subs).1 {
            const SEE: &str = " in this step: see ";
            if let Some((start, ids)) = comment.head.clone().split_once(SEE) {
                let names: Vec<String> = ids
                    .split(", ")
                    .map(|id| texts.get(id).cloned().unwrap_or_else(|| id.to_string()))
                    .collect();
                comment.head = format!("{start}{SEE}{}", names.join(" | "));
            }
            out.push(comment);
        }
    }
    out.sort();
    out
}

/// The comments of a Rust file from the tokens of its syntax tree: each comment token and each
/// attribute `doc`, with its first line, its last line, and its text. The test reads the tree
/// itself: it does not use the comment rules of the product.
fn tree_comments(text: &str) -> Vec<(usize, usize, String)> {
    use semilla_syntax::rs::{AstNode, Edition, NodeOrToken, SyntaxKind};
    let (file, _) = semilla_syntax::rs::parse_checked(text, Edition::Edition2021);
    let line = |offset: usize| text[..offset].matches('\n').count() + 1;
    let mut out = Vec::new();
    for element in file.syntax().descendants_with_tokens() {
        let (range, part) = match &element {
            NodeOrToken::Token(token)
                if matches!(
                    token.kind(),
                    SyntaxKind::COMMENT | SyntaxKind::OUTER_DOC_COMMENT | SyntaxKind::INNER_DOC_COMMENT
                ) =>
            {
                (token.text_range(), token.text().to_string())
            }
            NodeOrToken::Node(node) if node.kind() == SyntaxKind::ATTR => {
                let compact: String = node.text().to_string().chars().filter(|c| !c.is_whitespace()).collect();
                if !compact.starts_with("#[doc=") && !compact.starts_with("#![doc=") {
                    continue;
                }
                (node.text_range(), node.text().to_string())
            }
            _ => continue,
        };
        let (start, end) = (usize::from(range.start()), usize::from(range.end()));
        // The line end is not a part of the text of a comment (design 58.1): the token of a
        // line comment in a file with CR LF line ends has the CR.
        out.push((
            line(start),
            line(end.saturating_sub(1).max(start)),
            part.replace("\r\n", "\n").trim_end_matches('\r').to_string(),
        ));
    }
    out
}

/// Property 7 (design 58.11). Each comment with the mark "no edit in this step" is in the new
/// tree at its position: the comment tokens of those lines give the text. The same tokens are
/// in one file of the old tree, in the same order. No `docs` fact has a line of the comment. A comment shows one time. The count line
/// has the count of these comments, and an output with no such comment has no count line.
fn comment_problems(output: &str, old: &BTreeMap<String, Vec<u8>>, new: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen: BTreeSet<Comment> = BTreeSet::new();
    // The lines of a text as an output shows them: a hidden character is an escape.
    let shown = |text: &str| -> Vec<String> {
        text.split('\n')
            .map(|line| semilla_core::text::inline(line).trim_end().to_string())
            .collect()
    };
    let docs_lines = docs_fact_lines(output);
    for fact in facts(output) {
        for comment in comment_subs(&fact.subs).1 {
            let Some((_, rest)) = comment.head.split_once(NO_EDIT) else { continue };
            // R71.1-1: a comment over the budget shows its first lines, and the note after its
            // position gives the count of the lines ("(a large text: 30 lines, 2.6 kB; the first
            // 3 lines, 27 more lines; …)").
            let (rest, cut) = match rest.split_once(") (a large text: ") {
                Some((position, note)) => (format!("{position})"), Some(note.to_string())),
                None => (rest.to_string(), None),
            };
            let rest = rest.as_str();
            if !seen.insert(comment.clone()) {
                problems.push(format!("a comment shows two times: {}", comment.head));
                continue;
            }
            let Some(text) = &comment.text else {
                problems.push(format!("a comment with no edit has no text: {}", comment.head));
                continue;
            };
            let lines = match position_lines(rest.strip_suffix(')').unwrap_or(rest)) {
                Ok(lines) if !lines.is_empty() && lines.iter().all(|(file, old, _)| !old && *file == lines[0].0) => lines,
                _ => {
                    problems.push(format!(
                        "the position of a comment with no edit is not a range of lines of one file of the new tree: {}",
                        comment.head
                    ));
                    continue;
                }
            };
            let (file, first, last) = (&lines[0].0, lines[0].2, lines[lines.len() - 1].2);
            // Design 58.4, item 5: a comment with a line in a `docs` fact has an edit.
            if lines.iter().any(|line| docs_lines.contains(line)) {
                problems.push(format!("a `docs` fact has a line of a comment with no edit: {}", comment.head));
                continue;
            }
            let parts: Vec<(usize, usize, String)> = new
                .get(file)
                .map_or_default(|bytes| tree_comments(&String::from_utf8_lossy(bytes)))
                .into_iter()
                .filter(|(start, end, _)| first <= *start && *end <= last)
                .collect();
            let in_tree: Vec<String> = parts.iter().flat_map(|(_, _, part)| shown(part)).collect();
            let in_output: Vec<String> = text.iter().map(|line| line.trim_end().to_string()).collect();
            // A cut text: its lines are the first lines of the comment, and the note gives the
            // count of the lines of the comment.
            let number = |words: &str, before: &str| {
                words
                    .split(before)
                    .next()
                    .and_then(|head| head.rsplit(' ').next())
                    .and_then(|word| word.parse::<usize>().ok())
            };
            let in_tree = match &cut {
                Some(note) if number(note, " lines,") == Some(in_tree.len()) => in_tree.into_iter().take(in_output.len()).collect(),
                Some(note) => {
                    problems.push(format!(
                        "the note of a cut comment does not give the count of its lines ({}): {}",
                        in_tree.len(),
                        note
                    ));
                    continue;
                }
                None => in_tree,
            };
            if parts.is_empty() || in_tree != in_output {
                problems.push(format!("the comment tokens of the new tree at the position do not give the text of a comment with no edit: {}\n      the tree: {in_tree:?}\n      the output: {in_output:?}", comment.head));
                continue;
            }
            if !comment_in_old_tree(old, &parts) {
                problems.push(format!(
                    "no file of the old tree has the comment tokens of a comment with no edit: {}",
                    comment.head
                ));
            }
        }
    }
    let stated: Vec<&str> = output.lines().map(str::trim).filter_map(|line| line.strip_prefix("comments: ")).collect();
    let count = stated
        .first()
        .and_then(|line| line.split(' ').next())
        .and_then(|word| word.parse::<usize>().ok());
    if stated.len() > 1 || count != (!seen.is_empty()).then_some(seen.len()) {
        problems.push(format!(
            "the output has {} comment(s) with no edit; the count line(s): {stated:?}",
            seen.len()
        ));
    }
    problems
}

/// The lines of the `docs` facts, for an output that shows the positions (`status --verbose`).
fn docs_fact_lines(output: &str) -> BTreeSet<Line> {
    let mut docs_lines: BTreeSet<Line> = BTreeSet::new();
    for fact in facts(output).iter().filter(|fact| fact.head.ends_with("[docs]")) {
        for list in fact.subs.iter().filter_map(|sub| sub.strip_prefix("lines: ")) {
            docs_lines.extend(position_lines(list).unwrap_or_default());
        }
    }
    docs_lines
}

/// True if one Rust file of the old tree has the comment tokens `parts`, in the same order.
fn comment_in_old_tree(old: &BTreeMap<String, Vec<u8>>, parts: &[(usize, usize, String)]) -> bool {
    old.iter().filter(|(path, _)| path.as_bytes().ends_with(b".rs")).any(|(_, bytes)| {
        let mut next = 0;
        for (_, _, part) in tree_comments(&String::from_utf8_lossy(bytes)) {
            if parts.get(next).is_some_and(|(_, _, wanted)| *wanted == part) {
                next += 1;
            }
        }
        next == parts.len()
    })
}

/// The two equal sides of a text "`OLD` → `NEW`", if a fact line has them.
/// The tokens of a line for the eighth property: each word (a name, a keyword, a number), each
/// string literal, and each other character that is not white space. The runner has its own
/// lexer. A `,` and a `;` can be tokens with no meaning (design 52.2): they are not in the list.
fn simple_tokens(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let end = if c.is_whitespace() {
            at += 1;
            continue;
        } else if c == '"' {
            let mut end = at + 1;
            while end < chars.len() && chars[end] != '"' {
                end += if chars[end] == '\\' { 2 } else { 1 };
            }
            (end + 1).min(chars.len())
        } else if word(c) {
            (at..chars.len()).find(|index| !word(chars[*index])).unwrap_or(chars.len())
        } else {
            at + 1
        };
        let token: String = chars[at..end].iter().collect();
        if token != "," && token != ";" {
            out.push(token);
        }
        at = end;
    }
    out
}

/// Property 8 (design 59, B-e). The output of `status --verbose` lists each line that only the
/// rule of the equal tokens puts in a fact, with the item pair: "equal tokens: in `ITEM` (old
/// lines A-B of `F`, new lines C-D of `G`): LINES". The runner reads the two trees itself:
/// each token of such a line is in the text of the item of the other tree, as often as the
/// line has it. The check is weaker than the rule: it does not prove that the tree compare
/// pairs the token.
fn equal_token_problems(output: &str, old: &BTreeMap<String, Vec<u8>>, new: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let mut problems = Vec::new();
    let text = |tree: &BTreeMap<String, Vec<u8>>, file: &str| tree.get(file).map(|bytes| String::from_utf8_lossy(bytes).replace("\r\n", "\n"));
    for line in output.lines().map(str::trim).filter(|line| line.starts_with("equal tokens: in `")) {
        let parse = || -> Option<(usize, usize, String, usize, usize, String, String)> {
            let rest = line.split_once(" (old lines ")?.1;
            let (old_range, rest) = rest.split_once(" of `")?;
            let (old_file, rest) = rest.split_once("`, new lines ")?;
            let (new_range, rest) = rest.split_once(" of `")?;
            let (new_file, list) = rest.split_once("`): ")?;
            let range = |text: &str| -> Option<(usize, usize)> {
                let (a, b) = text.split_once('-')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            };
            let ((a, b), (c, d)) = (range(old_range)?, range(new_range)?);
            Some((a, b, old_file.to_string(), c, d, new_file.to_string(), list.to_string()))
        };
        let Some((a, b, old_file, c, d, new_file, list)) = parse() else {
            problems.push(format!("the line `{line}` has not the form of an equal-token line"));
            continue;
        };
        let Ok(lines) = position_lines(&list) else {
            problems.push(format!("the line `{line}` has no list of positions"));
            continue;
        };
        for (file, is_old, number) in lines {
            let (own, other, other_file, range) = if is_old {
                (old, new, &new_file, (c, d))
            } else {
                (new, old, &old_file, (a, b))
            };
            let (Some(own_text), Some(other_text)) = (text(own, &file), text(other, other_file)) else {
                problems.push(format!("`{line}`: a tree has no file `{file}` or `{other_file}`"));
                continue;
            };
            let Some(here) = own_text.lines().nth(number - 1) else {
                problems.push(format!("`{line}`: the file `{file}` has no line {number}"));
                continue;
            };
            let mut pool: BTreeMap<String, usize> = BTreeMap::new();
            for token in other_text.lines().skip(range.0 - 1).take(range.1 + 1 - range.0).flat_map(simple_tokens) {
                *pool.entry(token).or_default() += 1;
            }
            let mut need: BTreeMap<String, usize> = BTreeMap::new();
            for token in simple_tokens(here) {
                *need.entry(token).or_default() += 1;
            }
            let missing: Vec<String> = need
                .iter()
                .filter(|(token, count)| pool.get(*token).copied().unwrap_or(0) < **count)
                .map(|(token, _)| format!("`{token}`"))
                .collect();
            if !missing.is_empty() {
                problems.push(format!(
                    "`{line}`: the item of the other tree does not have the token(s) {} of the line {}{}:{number}",
                    missing.join(", "),
                    if is_old { "-" } else { "" },
                    file
                ));
            }
        }
    }
    problems
}

/// The full-text commands of an output (R76.1-1): each `semilla expand …`, to the end of the
/// command (a backquote, a parenthesis, a semicolon, or the end of the line), and each
/// `semilla status … --verbose` (a pointer of the form before batch 12b, also in a line of a
/// cut).
fn full_text_commands(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in text.lines() {
        for head in ["semilla expand ", "semilla status "] {
            let mut rest = line;
            while let Some(at) = rest.find(head) {
                let tail = &rest[at..];
                let end = tail.find(['`', ')', ';']).unwrap_or(tail.len());
                let command = tail[..end].trim().to_string();
                if !found.contains(&command) && (head == "semilla expand " || command.ends_with(" --verbose")) {
                    found.push(command);
                }
                rest = &tail[end..];
            }
        }
    }
    found
}

/// The last characters of a text, and the first characters of a text (on a character border).
fn tail_chars(text: &str, count: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(count)..].iter().collect()
}

fn head_chars(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// Property 14 (R76.1-1): each full-text command of an output works in the state after the
/// output (`folder`): it exits with 0, it prints a text, and it does not say "no open change
/// set". Each line with a cut of design 38.5 that names the command has its full line in the
/// text of the command: one line with the text before the cut and the text after it, and no
/// cut. A command of the size form of a fact (R71.1-1) prints no size form that names itself.
fn full_text_problems(work: &mut Work, folder: &Path, output: &str, state: &str) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    for command in full_text_commands(output) {
        let args: Vec<String> = command.split_whitespace().skip(1).map(str::to_string).collect();
        let run = work.semilla(folder, &args)?;
        let text = run.all();
        if run.code != 0 || text.contains("no open change set") || run.stdout.trim().is_empty() {
            problems.push(format!(
                "{state}: `{command}` does not print the full text (exit {}):\n{}",
                run.code,
                text.lines().take(6).collect::<Vec<_>>().join("\n")
            ));
            continue;
        }
        for line in output.lines().filter(|line| line.contains(&format!("`{command}` shows the full line"))) {
            let (Some(first), Some(last)) = (line.find("… ("), line.rfind(") …")) else {
                continue;
            };
            let (before, after) = (
                tail_chars(line[..first].trim_end_matches(", "), 30),
                head_chars(line[last + ") …".len()..].trim_start_matches(", "), 30),
            );
            if !text
                .lines()
                .any(|full| full.contains(before.trim()) && full.contains(after.trim()) && !full.contains("shows the full line"))
            {
                problems.push(format!(
                    "{state}: the text of `{command}` has no full line for the cut line `{}`",
                    line.trim()
                ));
            }
        }
        if text.contains(&format!("the full text: {command})")) {
            problems.push(format!(
                "{state}: the text of `{command}` has a text over the budget that names the same command"
            ));
        }
    }
    Ok(problems)
}

/// [R87.6-1] The claim templates of a full text: each piece in back quotes that starts with `#[`
/// of a line "MIR changes with no claim", and each template line of the AST map. One text is
/// one template (the nodes of one item share their template).
fn templates_of(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in text.lines() {
        let mut add = |template: &str| {
            if !found.iter().any(|known| known == template) {
                found.push(template.to_string());
            }
        };
        if line.contains("MIR changes with no claim: ") {
            for piece in line.split('`').filter(|piece| piece.starts_with("#[")) {
                add(piece);
            }
        }
        if let Some(template) = line.trim_start().strip_prefix("template: #[") {
            add(&format!("#[{template}"));
        }
        // [R102.7-2] Each statement of the remaining diff that explains a hunk (design 102).
        if let Some(rest) = line.trim_start().strip_prefix("to explain it: ") {
            for piece in rest.split('`').filter(|piece| piece.starts_with("#[") && piece.contains("fn ")) {
                add(piece);
            }
        }
    }
    found
}

/// [R106.6-1] The counts of the count line of design 106: `changed lines: T; stated: S (form: F,
/// sentence only: Q; N statements); for Semilla: R; guaranteed by Semilla: G (…); proposed by
/// Semilla: P (K statements); no proposal: U (H hunks)`. [R130-4] With the part `no form (a new
/// construct is proposed by the agent): C`, the last count is C (else 0): T = S + C + R.
fn line_counts(line: &str) -> Option<[usize; 9]> {
    let rest = line.trim_start().strip_prefix("changed lines: ")?;
    let number = |text: &str| text.trim().parse::<usize>().ok();
    let (total, rest) = rest.split_once("; stated: ")?;
    let (stated, rest) = rest.split_once(" (form: ")?;
    let (form, rest) = rest.split_once(", sentence only: ")?;
    let (sentence, rest) = rest.split_once("; ")?;
    let (_, rest) = rest.split_once(')')?;
    // [R130-4] The lines of a new construct: a group of their own, only when it has a line.
    let (construct, rest) = match rest.strip_prefix("; no form (a new construct is proposed by the agent): ") {
        Some(rest) => rest.split_once("; for Semilla: ").map(|(count, rest)| (number(count), rest))?,
        None => (Some(0), rest.strip_prefix("; for Semilla: ")?),
    };
    let (semilla, rest) = rest.split_once("; guaranteed by Semilla: ")?;
    let (guaranteed, rest) = rest.split_once(" (")?;
    let (_, rest) = rest.split_once("); proposed by Semilla: ")?;
    let (proposed, rest) = rest.split_once(" (")?;
    let (_, rest) = rest.split_once("); no proposal: ")?;
    let (remaining, rest) = rest.split_once(" (")?;
    let hunks = rest.split(' ').next()?;
    number(hunks).is_some().then_some([
        number(total)?,
        number(stated)?,
        number(form)?,
        number(sentence)?,
        number(semilla)?,
        number(guaranteed)?,
        number(proposed)?,
        number(remaining)?,
        construct?,
    ])
}

/// Property 19 (R106.6-1, R102.7-1, design 106): each changed line is in exactly one group, and
/// the remaining diff has the lines with no proposal. The count line of the step output has the
/// sums T = S + R, S = F + Q, and R = G + P + U; the last line `remaining diff: H hunk(s), U of T
/// changed line(s) with no proposal; P proposed by Semilla (…)` has the same counts; `semilla
/// remaining --step 0` prints U lines with the mark `-` or `+` in H hunks.
fn partition_problems(work: &mut Work, folder: &Path, output: &str, state: &str) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    let Some([total, stated, form, sentence, semilla, guaranteed, proposed, remaining, construct]) = output.lines().find_map(line_counts) else {
        problems.push(format!("{state}: the step output has no count line `changed lines: …`"));
        return Ok(problems);
    };
    if stated + construct + semilla != total || form + sentence != stated || guaranteed + proposed + remaining != semilla {
        problems.push(format!("{state}: the groups of the changed lines do not sum: {total} changed, {stated} stated ({form} form, {sentence} sentence), {semilla} for Semilla ({guaranteed} guaranteed, {proposed} proposed, {remaining} with no proposal)"));
    }
    let last = output.lines().rev().find_map(|line| line.strip_prefix("remaining diff: "));
    let Some(last) = last else {
        problems.push(format!("{state}: the output has no last line `remaining diff: …`"));
        return Ok(problems);
    };
    let words: Vec<&str> = last.split([' ', ',', ';']).filter(|word| !word.is_empty()).collect();
    let (hunks, lines, all) = (
        words.first().and_then(|word| word.parse::<usize>().ok()),
        words.get(2).and_then(|word| word.parse::<usize>().ok()),
        words.get(4).and_then(|word| word.parse::<usize>().ok()),
    );
    let proposed_last = last
        .split_once("; ")
        .and_then(|(_, rest)| rest.split(' ').next())
        .and_then(|word| word.parse::<usize>().ok());
    if lines != Some(remaining) || all != Some(total) || proposed_last != Some(proposed) {
        problems.push(format!(
            "{state}: the last line `remaining diff: {last}` does not agree with the count line ({remaining} of {total}, {proposed} proposed)"
        ));
    }
    let run = work.semilla(folder, &["remaining".to_string(), "--step".to_string(), "0".to_string()])?;
    let marked = run
        .stdout
        .lines()
        .filter(|line| (line.starts_with('-') && !line.starts_with("--- ")) || (line.starts_with('+') && !line.starts_with("+++ ")))
        .count();
    let heads = run.stdout.lines().filter(|line| line.starts_with("@@ ")).count();
    if marked != remaining || Some(heads) != hunks {
        problems.push(format!(
            "{state}: `semilla remaining --step 0` has {marked} changed line(s) in {heads} hunk(s); the step has {remaining} in {hunks:?}:\n{}",
            run.all()
        ));
    }
    Ok(problems)
}

/// Property 21 (R106.22-1) and property 22 (R106.23-1): each compiled difference has one
/// class, and each mismatch of the map check is named. The line `map check: N compiled
/// difference(s): D direct, I indirect, C with no cause in the source; M mismatch(es)` has
/// D + I + C <= N <= D + I + C + M (a difference with no class is a mismatch), M lines
/// `! map check mismatch`, and M is zero, or a `must_match` line of the case names each
/// mismatch (an alarm that the case keeps on purpose).
fn class_problems(output: &str, named: &[String]) -> Result<Vec<String>, String> {
    let Some(rest) = output.lines().find_map(|line| line.trim_start().strip_prefix("map check: ")) else {
        return Ok(Vec::new());
    };
    let counts: Vec<usize> = rest.split([',', ' ', ';']).filter_map(|word| word.parse::<usize>().ok()).collect();
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("! map check mismatch ("))
        .collect();
    let mut problems = Vec::new();
    match counts[..] {
        [total, direct, indirect, build, mismatches]
            if (direct + indirect + build..=direct + indirect + build + mismatches).contains(&total) && mismatches == lines.len() => {}
        _ => problems.push(format!(
            "the counts of the line `map check: {rest}` do not sum, or do not count each mismatch line"
        )),
    }
    let patterns = named
        .iter()
        .map(|pattern| Pattern::new(pattern))
        .collect::<Result<Vec<Pattern>, String>>()?;
    problems.extend(
        lines
            .iter()
            .filter(|line| !patterns.iter().any(|pattern| pattern.finds(line)))
            .map(|line| format!("a mismatch of the map check, and no `must_match` line of the case names it: {line}")),
    );
    Ok(problems)
}

/// Property 23 (R119-10): the consequences of expanded code (G2), with no list of macros.
///
/// 1. No line of the git diff is in a consequence: the place of a consequence is no line of
///    the `lines:` list of an entry, and the count `C consequence(s)` of the count line is the
///    count of the consequence lines (each one is outside the changed lines of the count).
/// 2. No consequence has a changed definition on its chain: no entry of the step changes the
///    macro of the call of a consequence (the words `changed macro` with its name), and no consequence line names
///    a changed definition.
/// 3. Each consequence names the stated edits that it comes from: each entry after `follows
///    from` is an entry of the step, and its state line is a statement that holds or a
///    guarantee of Semilla.
fn expanded_problems(output: &str) -> Vec<String> {
    let lines: Vec<&str> = output.lines().map(str::trim_start).collect();
    let consequences: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("expanded code: consequence: "))
        .collect();
    let mut problems = Vec::new();
    let more = lines.iter().any(|line| line.starts_with("expanded code: … "));
    let counted = output
        .split_once("; expanded code: ")
        .and_then(|(_, rest)| rest.split(' ').next()?.parse::<usize>().ok());
    // [R119-14] A joined line stands for the count of its calls (`at N calls: …`) or of its
    // equal lines at one call (`(N times)`).
    let places = |line: &str| -> (usize, Vec<String>) {
        let text = line
            .split_once("in the expanded code of `")
            .and_then(|(_, rest)| rest.split_once("` at "))
            .map_or("", |(_, rest)| rest.split("; ").next().unwrap_or_default().trim_end_matches(" (R119-10)"));
        let (text, times) = match text.split_once(" (") {
            Some((text, times)) => (text, times.split(' ').next().and_then(|n| n.parse().ok())),
            None => (text, None),
        };
        let (calls, list) = match text.split_once(" calls: ") {
            Some((count, list)) => (count.parse().unwrap_or(1), list),
            None => (1, text),
        };
        (
            times.unwrap_or(calls),
            list.split(", ").filter(|place| *place != "…").map(str::to_string).collect(),
        )
    };
    let total: usize = consequences.iter().map(|line| places(line).0).sum();
    if !more && counted.unwrap_or(0) != total {
        problems.push(format!(
            "the count line gives {counted:?} consequence(s), and the consequence lines give {total}"
        ));
    }
    let changed: Vec<&str> = lines.iter().filter(|line| line.starts_with("lines: ")).copied().collect();
    for line in &consequences {
        let (_, list) = places(line);
        if let Some(place) = list
            .iter()
            .find(|place| changed.iter().any(|lines| lines.split([' ', ',']).any(|word| word == place.as_str())))
        {
            problems.push(format!("a consequence is at a changed line of the git diff ({place}): {line}"));
        }
        let name = line
            .split_once("in the expanded code of `")
            .and_then(|(_, rest)| rest.split('!').next())
            .unwrap_or_default();
        if line.contains("changed definition") || output.contains(&format!("changed macro `{name}`")) {
            problems.push(format!("a consequence has a changed definition on its chain: {line}"));
        }
        let ids = line
            .strip_prefix("follows from ")
            .and_then(|rest| rest.split(" (").next())
            .unwrap_or_default();
        for id in ids.split(", ").filter(|id| !id.is_empty()) {
            let state = lines.iter().skip_while(|entry| !entry.starts_with(&format!("◆ {id} "))).find(|entry| {
                ["stated by ", "guaranteed by ", "follows ", "remaining", "proposed"]
                    .iter()
                    .any(|word| entry.starts_with(word))
            });
            let holds = |state: &str| {
                (state.starts_with("stated by ") && state.contains(": the form holds"))
                    || state.starts_with("guaranteed by Semilla")
                    || state.starts_with("follows ")
            };
            if !state.is_some_and(|state| holds(state)) {
                problems.push(format!(
                    "a consequence names {id}, and no statement that holds or guarantee explains {id}: {line}"
                ));
            }
        }
        if ids.is_empty() {
            problems.push(format!("a consequence names no stated edit: {line}"));
        }
    }
    problems.extend(repeat_problems(&lines));
    problems
}

/// [R119-17] Part 4 of property 23: no line of expanded code under an entry has only the code of
/// the edit of that entry (its old text and its new text are each a part of the text of the
/// entry, with no layout). A line with a changed definition on its chain, or from more than one
/// entry, stays.
fn repeat_problems(lines: &[&str]) -> Vec<String> {
    // A line that names one entry as its source; a line from more entries has the code of more
    // than one edit.
    let one_entry = |rest: &str| {
        rest.split_once("from ")
            .and_then(|(_, ids)| ids.split([' ', ',']).next())
            .is_some_and(|id| !rest.contains(&format!("from {id}, ")))
            && !rest.contains("(R119-12")
    };
    let flat = |text: &str| text.split_whitespace().collect::<String>();
    let repeats = |head: &str, line: &str| {
        line.strip_prefix("expanded code: ")
            .filter(|rest| !head.is_empty() && !rest.contains("changed definition") && one_entry(rest))
            .and_then(|rest| rest.split_once(": `"))
            .and_then(|(_, rest)| rest.split_once(" in the expanded code of "))
            .and_then(|(texts, _)| texts.split_once(" → "))
            .map(|(old, new)| [old, new].map(|text| flat(text.trim_matches('`'))))
            .is_some_and(|texts| {
                texts
                    .iter()
                    .all(|text| !text.is_empty() && text != "(nonode)" && flat(head).contains(text.as_str()))
            })
    };
    lines
        .iter()
        .scan("", |head, line| {
            if line.starts_with("◆ ") {
                *head = line;
            }
            Some((*head, *line))
        })
        .filter(|(head, line)| repeats(head, line))
        .map(|(_, line)| format!("a line of expanded code only repeats the edit of its entry: {line}"))
        .collect()
}

/// [R106.11-1] The view of pass A in the output of a step: the count of the changed nodes, the
/// owner of each node (`claim IDS`, `Semilla`, or `not mapped`), the nodes of each entry, and
/// the lines of the remaining diff.
#[derive(Debug, Default, PartialEq, Eq)]
struct PassA {
    nodes: Option<usize>,
    owners: BTreeMap<usize, String>,
    entries: BTreeSet<Vec<usize>>,
    remaining: Vec<String>,
    /// [R110.4-1] The result of each statement of the block "what each statement proves": the
    /// method with its place, and the result (`the form holds`, `false`, `not placed`, …).
    results: BTreeMap<String, String>,
    /// [R134-6] Each statement whose cause is an error of the compiler in the intent file at
    /// the statement (R105.7-3).
    compiler_errors: BTreeSet<String>,
}

/// [R134-6] The start of the cause of a statement at an error of the compiler in the intent file.
const COMPILER_ERROR_CAUSE: &str = "cause: the compiler gives an error at this statement";

/// [R110.4-1] The statement and the result of a line of the block "what each statement proves":
/// `METHOD at FILE:LINE (…): RESULT; …`.
fn statement_result(line: &str) -> Option<(String, String)> {
    let (head, rest) = line.split_once("): ")?;
    let (statement, _) = head.rsplit_once(" (")?;
    let (_, place) = statement.rsplit_once(" at ")?;
    let (_, line) = place.rsplit_once(':')?;
    (!line.is_empty() && line.chars().all(|character| character.is_ascii_digit()))
        .then(|| (statement.to_string(), rest.split(';').next().unwrap_or_default().to_string()))
}

/// [R106.11-1] The view of pass A from the full text of a step (`semilla expand --step 0`) and
/// from its remaining diff (`semilla remaining --step 0`). A node line is `nI OWNER …`, and a
/// node of an entry ends with ` in ENTRY`.
fn pass_a_view(full_text: &str, remaining: &str) -> PassA {
    let mut view = PassA::default();
    let mut entries: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let block: Vec<&str> = full_text
        .lines()
        .map(str::trim_start)
        .skip_while(|line| *line != "what each statement proves:")
        .collect();
    view.results = block.iter().filter_map(|line| statement_result(line)).collect();
    view.compiler_errors = block
        .windows(2)
        .filter(|pair| pair[1].starts_with(COMPILER_ERROR_CAUSE))
        .filter_map(|pair| statement_result(pair[0]).map(|(statement, _)| statement))
        .collect();
    for line in full_text.lines().map(str::trim_start) {
        if let Some(count) = line.strip_prefix("each changed node (of ").and_then(|rest| rest.strip_suffix("):")) {
            view.nodes = count.parse().ok();
            continue;
        }
        let Some((number, rest)) = line.strip_prefix('n').and_then(|rest| rest.split_once(' ')) else {
            continue;
        };
        let Ok(number) = number.parse::<usize>() else { continue };
        let owner = if let Some(ids) = rest.strip_prefix("mapped by claim ") {
            format!("claim {}", ids.split(' ').next().unwrap_or_default())
        } else if rest.starts_with("mapped by Semilla") {
            "Semilla".to_string()
        } else if rest.starts_with("not mapped") {
            "not mapped".to_string()
        } else {
            continue;
        };
        view.owners.insert(number, owner);
        if let Some((_, entry)) = rest.rsplit_once(" in ")
            && !entry.is_empty()
            && entry.chars().all(|character| character.is_ascii_alphanumeric())
        {
            entries.entry(entry.to_string()).or_default().push(number);
        }
    }
    view.entries = entries.into_values().collect();
    view.remaining = remaining
        .lines()
        .filter(|line| line.starts_with("@@ ") || (line.starts_with(['-', '+']) && !line.starts_with("--- ") && !line.starts_with("+++ ")))
        .map(str::to_string)
        .collect();
    view
}

/// [R106.11-1] The differences of the view of pass A with pass B (`full`) and with no pass B
/// (`alone`): pass B never adds or removes an entry, never moves a node to another entry or to
/// another owner, and never changes a line of the remaining diff.
fn pass_b_differences(full: &PassA, alone: &PassA) -> Vec<String> {
    let mut problems = Vec::new();
    if full.nodes != alone.nodes {
        problems.push(format!(
            "the count of the changed nodes is {:?} with pass B and {:?} with no pass B",
            full.nodes, alone.nodes
        ));
    }
    let numbers: BTreeSet<&usize> = full.owners.keys().chain(alone.owners.keys()).collect();
    let owners: Vec<String> = numbers
        .into_iter()
        .filter(|number| full.owners.get(number) != alone.owners.get(number))
        .map(|number| {
            let word = |owner: Option<&String>| owner.map_or("no node", String::as_str).to_string();
            format!("n{number}: {} / {}", word(full.owners.get(number)), word(alone.owners.get(number)))
        })
        .collect();
    if !owners.is_empty() {
        problems.push(format!(
            "the owner of a node differs (with pass B / with no pass B): {}",
            owners.join(", ")
        ));
    }
    if full.entries != alone.entries {
        let text = |entries: &BTreeSet<Vec<usize>>| {
            entries
                .iter()
                .filter(|nodes| !full.entries.contains(*nodes) || !alone.entries.contains(*nodes))
                .map(|nodes| format!("{{{}}}", nodes.iter().map(|node| format!("n{node}")).collect::<Vec<_>>().join(" ")))
                .collect::<Vec<_>>()
                .join(" ")
        };
        problems.push(format!(
            "the entries differ: with pass B {}; with no pass B {}",
            text(&full.entries),
            text(&alone.entries)
        ));
    }
    let results: Vec<String> = full
        .results
        .iter()
        .filter(|(statement, result)| alone.results.get(*statement) != Some(*result))
        // [R134-6] The error of the compiler in the intent file makes a statement false (R105.7-3).
        // The compile of the intent crate links the builds of the two versions, so a run with no
        // pass B has no such error before the build: the claim is "stated" there (R134-3), and the
        // check in the background gives "false" with the messages of the compiler.
        .filter(|(statement, result)| {
            !(full.compiler_errors.contains(*statement)
                && result.as_str() == "false"
                && alone.results.get(*statement).map(String::as_str) == Some("stated"))
        })
        .map(|(statement, result)| {
            format!(
                "{statement}: {result} / {}",
                alone.results.get(statement).map_or("no statement", String::as_str)
            )
        })
        .collect();
    if !results.is_empty() {
        problems.push(format!(
            "the result of a statement differs (with pass B / with no pass B): {}",
            results.join(", ")
        ));
    }
    if full.remaining != alone.remaining {
        problems.push(format!(
            "the remaining diff differs: {} line(s) with pass B, {} with no pass B",
            full.remaining.len(),
            alone.remaining.len()
        ));
    }
    problems
}

/// [R106.11-1] Property 20 (design 106): pass B never changes pass A. A new copy of the
/// repository at the path of the first copy runs the step with no compiled code (`--fast`, with
/// no background worker: the compare of the compiled bodies does not run), and the view of pass
/// A of the two copies is the same. [R112.2-6] The new copy has the path and a copy of the cache of
/// the first copy, so its run reads the front end records of the two versions from the store.
fn pass_b_problems(work: &mut Work, first: &Path, options: &[String]) -> Result<Vec<String>, String> {
    let (full_view, stated) = pass_a_of(work, first)?;
    // The first copy and its cache stay as they are for the later checks: the run with no pass
    // B gets a copy of the cache (a run writes the record of its printed text to the cache).
    let full = first.join("repo-full");
    let cache = first.join("cache-full");
    std::fs::rename(first.join("repo"), &full).map_err(|error| format!("the move of the first copy: {error}"))?;
    std::fs::rename(first.join("cache"), &cache).map_err(|error| format!("the move of the cache: {error}"))?;
    copy_dir(&work.folder.join("template"), &first.join("repo")).map_err(|error| format!("the copy of the repository: {error}"))?;
    copy_dir(&cache, &first.join("cache")).map_err(|error| format!("the copy of the cache: {error}"))?;
    let mut more = options.to_vec();
    more.push("--fast".to_string());
    NO_WORKER.with(|flag| flag.set(true));
    let step = work.step(first, &more);
    NO_WORKER.with(|flag| flag.set(false));
    // `None`: the step with no pass B stops with an error.
    let alone = step.and_then(|run| {
        if run.code == 2 {
            Ok(None)
        } else {
            pass_a_of(work, first).map(|(view, _)| Some(view))
        }
    });
    for (copy, kept) in [("repo", &full), ("cache", &cache)] {
        std::fs::remove_dir_all(first.join(copy)).map_err(|error| format!("the removal of the {copy} with no pass B: {error}"))?;
        std::fs::rename(kept, first.join(copy)).map_err(|error| format!("the move of the first {copy}: {error}"))?;
    }
    let Some(alone) = alone? else {
        return Ok(vec!["the step with no pass B stops with an error".to_string()]);
    };
    // [R106.23-2] A statement that the compiled check finds false gives its places back to
    // Semilla: the map of the full run differs, and the output names this cause.
    if stated {
        return Ok(Vec::new());
    }
    Ok(pass_b_differences(&full_view, &alone))
}

/// [R106.11-1] The view of pass A of the step of a copy (with no background worker), and true
/// when the map check names a false statement whose places go back to Semilla.
fn pass_a_of(work: &mut Work, folder: &Path) -> Result<(PassA, bool), String> {
    NO_WORKER.with(|flag| flag.set(true));
    let full_text = work.semilla(folder, &["expand".to_string(), "--step".to_string(), "0".to_string()]);
    let remaining = work.semilla(folder, &["remaining".to_string(), "--step".to_string(), "0".to_string()]);
    NO_WORKER.with(|flag| flag.set(false));
    let full_text = full_text?;
    Ok((
        pass_a_view(&full_text.stdout, &remaining?.stdout),
        full_text.stdout.contains(FALSE_STATEMENT_CAUSE),
    ))
}

/// [R106.23-2] The words of the map check for a false statement whose places go back to Semilla.
const FALSE_STATEMENT_CAUSE: &str = "is false; Semilla describes its places (R106.23-2)";

/// [R106.11-1] The file of the cases that fail property 20 now (a list that only gets shorter:
/// each step of design 106.11 removes cases from it).
fn pass_b_known_file() -> PathBuf {
    cases_dir().join("pass_b_off.known")
}

/// [R106.11-1] The known list of property 20 and the results of this run.
struct PassB {
    /// The cases of the file: each one fails property 20 at the last write run.
    known: BTreeSet<String>,
    /// The cases of this run that fail property 20 (with the kinds of their differences), and
    /// the cases of this run that pass it.
    failing: BTreeMap<String, String>,
    passing: BTreeSet<String>,
}

impl PassB {
    fn read() -> Self {
        let text = std::fs::read_to_string(pass_b_known_file()).unwrap_or_default();
        let known = text
            .lines()
            .map(|line| line.split_once('#').map_or(line, |(case, _)| case).trim())
            .filter(|case| !case.is_empty())
            .map(str::to_string)
            .collect();
        Self {
            known,
            failing: BTreeMap::new(),
            passing: BTreeSet::new(),
        }
    }

    /// The problem of one case: a difference of a case that is not in the list, or a case of
    /// the list that passes now (the list only gets shorter). A write run writes the list.
    fn result(&mut self, case: &str, differences: Option<Vec<String>>, write: bool) -> Option<String> {
        let differences = differences?;
        let known = self.known.contains(case);
        if differences.is_empty() {
            self.passing.insert(case.to_string());
            return (known && !write)
                .then(|| "the case passes property 20 now: remove it from `tests/cases/pass_b_off.known` (or run a write run)".to_string());
        }
        let kinds: Vec<&str> = differences
            .iter()
            .filter_map(|text| {
                // The words of a statement name (`fn count`) are no kind: a difference of a result
                // has its own start.
                if text.starts_with("the result of a statement") {
                    return Some("result");
                }
                ["count", "owner", "entries", "remaining", "error"]
                    .into_iter()
                    .find(|kind| text.contains(kind))
            })
            .collect();
        self.failing.insert(case.to_string(), kinds.join(", "));
        // A case of the known list prints its differences, so that a run of the case shows them.
        if known {
            println!("{case}: property 20 (known):\n    {}", differences.join("\n    "));
        }
        (!known && !write).then(|| {
            format!(
                "pass B changes pass A (R106.11-1; the step with `--fast` against the step):\n    {}",
                differences.join("\n    ")
            )
        })
    }

    /// Prints the counts, and a write run writes the list again: the cases of this run by
    /// their result, and each other case of the list as it was.
    fn finish(&self, write: bool) {
        println!(
            "property 20 (pass B off, R106.11-1): {} case(s) pass, {} fail ({} in the known list of {})",
            self.passing.len(),
            self.failing.len(),
            self.failing.keys().filter(|case| self.known.contains(*case)).count(),
            self.known.len()
        );
        if write {
            let old = std::fs::read_to_string(pass_b_known_file()).unwrap_or_default();
            let mut list: BTreeMap<String, String> = old
                .lines()
                .filter(|line| !line.starts_with('#'))
                .filter_map(|line| {
                    let (case, kinds) = line.split_once('#').unwrap_or((line, ""));
                    let case = case.trim();
                    (!case.is_empty() && !self.passing.contains(case)).then(|| (case.to_string(), kinds.trim().to_string()))
                })
                .collect();
            list.extend(self.failing.iter().map(|(case, kinds)| (case.clone(), kinds.clone())));
            let mut text = String::from(
                "# The cases that fail property 20 of the case runner (R106.11-1, design 106): with no pass B\n\
                 # (`semilla step --fast`), the entries, the owners, or the remaining diff differ. Only a\n\
                 # write run adds a case; a case that passes must leave the list. After `#`: the kinds of\n\
                 # the differences (the count of the nodes, the owners, the entries, the remaining diff).\n",
            );
            for (case, kinds) in list {
                let _ = writeln!(text, "{case}  # {kinds}");
            }
            std::fs::write(pass_b_known_file(), text).unwrap();
        }
    }
}

/// Property 16 (R87.6-1, design 87): each template that the step prints passes `semilla intent
/// check` with `true` in place of each `…`, all in one intent file (the full text of the step).
fn template_problems(work: &mut Work, folder: &Path, state: &str) -> Result<Vec<String>, String> {
    let run = work.semilla(folder, &["expand".to_string(), "--step".to_string(), "0".to_string()])?;
    let found = templates_of(&run.stdout);
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let file = folder.join("templates.rs");
    let text = format!(
        "use semilla_intent::prelude::*;\n\n{}\n",
        found.iter().map(|template| template.replace('…', "true")).collect::<Vec<_>>().join("\n")
    );
    std::fs::write(&file, &text).map_err(|error| error.to_string())?;
    // [R107.1-1] The templates of step 0 compile against the configurations of step 0.
    let check = work.semilla(
        folder,
        &[
            "intent".to_string(),
            "check".to_string(),
            file.display().to_string(),
            "--step".to_string(),
            "0".to_string(),
        ],
    )?;
    if check.code != 0 {
        return Ok(vec![format!(
            "{state}: the {} template(s) of the step do not pass `semilla intent check`:\n{}\n{}",
            found.len(),
            text,
            check
                .all()
                .lines()
                .filter(|line| line.starts_with("error") || line.contains("-->"))
                .take(12)
                .collect::<Vec<_>>()
                .join("\n")
        )]);
    }
    Ok(Vec::new())
}

/// [R97.8-1] The templates of the closure form of `#[rewrite]` in an output (design 97): each text
/// in back quotes that starts with `#[rewrite`.
fn closure_templates_of(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in text.lines() {
        for piece in line
            .split('`')
            .filter(|piece| piece.starts_with("#[rewrite") && piece.contains("fn ") && piece.contains('|'))
        {
            if !found.iter().any(|known| known == piece) {
                found.push(piece.to_string());
            }
        }
    }
    found
}

/// Property 17 (R97.8-1, design 97): each template of the closure form that the step output
/// prints passes `semilla intent check` as it is (no text changes), all in one intent file.
///
/// [R107.1-1] After a stored step, the check compiles against the configurations of step 0.
fn closure_template_problems(work: &mut Work, folder: &Path, output: &str, state: &str, stored: bool) -> Result<Vec<String>, String> {
    let found = closure_templates_of(output);
    if found.is_empty() {
        return Ok(Vec::new());
    }
    CLOSURE_TEMPLATES.fetch_add(found.len(), Ordering::SeqCst);
    let file = folder.join("closures.rs");
    let text = format!("use semilla_intent::prelude::*;\n\n{}\n", found.join("\n"));
    std::fs::write(&file, &text).map_err(|error| error.to_string())?;
    let mut args = vec!["intent".to_string(), "check".to_string(), file.display().to_string()];
    if stored {
        args.extend(["--step".to_string(), "0".to_string()]);
    }
    let check = work.semilla(folder, &args)?;
    if check.code != 0 {
        return Ok(vec![format!(
            "{state}: the {} template(s) of the closure form do not pass `semilla intent check` as they are:\n{}\n{}",
            found.len(),
            text,
            check
                .all()
                .lines()
                .filter(|line| line.starts_with("error") || line.contains("-->"))
                .collect::<Vec<_>>()
                .join("\n")
        )]);
    }
    Ok(Vec::new())
}

/// [R130-5] The statements of the method form that an output prints: each statement that
/// confirms a proposal (`to confirm it: `…``) and each statement of the remaining diff (`to
/// explain it: `s.…``), one time each, in their order. A text of several statements gives each
/// one.
fn printed_forms(output: &str) -> Vec<String> {
    let mut unique: Vec<String> = Vec::new();
    output
        .lines()
        .filter_map(|line| line.split_once("to confirm it: `").or_else(|| line.split_once("to explain it: `")))
        .filter_map(|(_, rest)| rest.starts_with("s.").then(|| rest.find(");`").map(|end| rest[..end + 2].to_string()))?)
        .flat_map(|text| {
            text.split("); s.")
                .map(|part| {
                    let part = if part.starts_with("s.") { part.to_string() } else { format!("s.{part}") };
                    if part.ends_with(");") { part } else { format!("{part});") }
                })
                .collect::<Vec<_>>()
        })
        .for_each(|form| {
            if !unique.contains(&form) {
                unique.push(form);
            }
        });
    unique
}

/// [R130-5] The result that a pasted statement must give: "new construct" for `new_construct`,
/// "stated" for a text on a file that is not Rust code, and "the form holds" for each form.
fn wanted_result(form: &str) -> &'static str {
    if form.starts_with("s.new_construct(") {
        "new construct"
    } else if form.starts_with("s.changed(") || form.starts_with("s.reason_for(") {
        "stated"
    } else {
        "the form holds"
    }
}

/// [R130-17] A printed command (to run again, to state it, a hint) gives the option `--change`
/// only for a file that is not Rust code: a text on Rust code is removed (R130-1). A key with a
/// path (`::`) or a `.rs` file is a printed removed option.
fn removed_option_problems(output: &str, state: &str) -> Vec<String> {
    let rust = |part: &str| {
        let file = part.split(':').next().unwrap_or(part);
        part.contains("::") || Path::new(file).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
    };
    // [R130-18] A reason on Rust code is removed like a `--change` text: no printed command or
    // statement gives one. Only a fact with a cause that is not about the text of a `.rs` file (a
    // mode, a link, a submodule: a line of the output names the file and the cause) keeps one.
    let file_cause = |key: &str| {
        let file = key.trim_end_matches(':');
        output.lines().any(|line| {
            line.contains(file)
                && ["a file mode (", "a symbolic link (", "a submodule ("]
                    .iter()
                    .any(|cause| line.contains(cause))
        })
    };
    ["--change '", "--reason '", "s.reason_for(\""]
        .iter()
        .flat_map(|start| {
            output
                .split(start)
                .skip(1)
                .filter_map(|rest| rest.split_once(['=', '"']).map(|(key, _)| key))
                .filter(|key| !key.contains(['\'', ' ', '\n']) && key.split(',').any(rust))
                .filter(|key| *start == "--change '" || key.contains("::") || !file_cause(key))
                .map(move |key| format!("{state}: a printed command has a removed option (R130-1, R130-18): `{start}{key}…`"))
        })
        .collect()
}

/// [R130-5] Property 17 (the printed forms): each statement that the output prints is pasted,
/// with a reason, into one intent file, and `semilla remaining --intent FILE --step 0` gives
/// its wanted result for each one ([`wanted_result`]). No printed statement is a text on Rust
/// code (R130-1).
fn method_hint_problems(work: &mut Work, folder: &Path, output: &str, state: &str, stored: bool) -> Result<Vec<String>, String> {
    let found = printed_forms(output);
    if found.is_empty() || !stored {
        return Ok(Vec::new());
    }
    let mut problems: Vec<String> = found
        .iter()
        .filter(|form| form.starts_with("s.changed(") && (form.contains("after::") || form.contains(".rs\"")))
        .map(|form| format!("{state}: a printed statement is a text on Rust code (R130-1): `{form}`"))
        .collect();
    let file = folder.join("method_hints.rs");
    let text = format!(
        "/// The forms of the step.\nfn hints(s: &mut Step) {{\n{}\n}}\n",
        found
            .iter()
            .map(|form| format!("    {}", form.replace(", \"\");", ", \"The reason.\");")))
            .collect::<Vec<_>>()
            .join("\n")
    );
    std::fs::write(&file, &text).map_err(|error| error.to_string())?;
    let args = ["remaining", "--intent", &file.display().to_string(), "--step", "0"].map(str::to_string);
    let all = work.semilla(folder, &args)?.all();
    // Each statement of the file has one line `s.METHOD at FILE:LINE (group `hints`, …): RESULT`.
    let results: BTreeMap<usize, String> = all
        .lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once("method_hints.rs:")?;
            let (number, rest) = rest.split_once(' ')?;
            let (_, result) = rest.split_once("): ")?;
            Some((number.parse().ok()?, result.split(';').next()?.to_string()))
        })
        .collect();
    problems.extend(found.iter().enumerate().filter_map(|(at, form)| {
        let kind = form.split('(').next().unwrap_or_default();
        let wanted = wanted_result(form);
        let result = results.get(&(at + 3)).map_or("no result", String::as_str);
        let holds = result == wanted;
        if let Some((_, printed, held)) = PRINTED_FORMS.iter().find(|(name, _, _)| *name == kind) {
            printed.fetch_add(1, Ordering::SeqCst);
            held.fetch_add(usize::from(holds), Ordering::SeqCst);
        }
        (!holds).then(|| format!("{state}: the printed statement `{form}` gives `{result}`, not `{wanted}`, when it is pasted"))
    }));
    METHOD_HINTS.fetch_add(found.len(), Ordering::SeqCst);
    Ok(problems)
}

/// [R130-5] The methods of the printed statements, each with the count that property 17
/// pasted and the count that gave the wanted result.
static PRINTED_FORMS: [(&str, AtomicUsize, AtomicUsize); 23] = [
    ("s.rewritten_in", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.rewritten", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.added", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.removed", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.became", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.moved_code", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.reshaped", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.new_construct", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.head_changed", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.body_changed", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.inserted_in", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.deleted_in", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.doc_test_added", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.doc_test_changed", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.doc_test_removed", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.changed", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.reason_for", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.dependency_added", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.dependency_removed", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.dependency_changed", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.feature_added", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.feature_removed", AtomicUsize::new(0), AtomicUsize::new(0)),
    ("s.feature_changed", AtomicUsize::new(0), AtomicUsize::new(0)),
];

/// The count of the printed statements that property 17 pasted.
static METHOD_HINTS: AtomicUsize = AtomicUsize::new(0);

/// The count of the templates of the closure form that property 17 checked.
static CLOSURE_TEMPLATES: AtomicUsize = AtomicUsize::new(0);

/// [R90.5-3] The counts of the coverage line of the map of the diff: "changed nodes: N in M
/// entries; K real edits (S stated by the agent); J not mapped" (design 90).
fn map_counts(line: &str) -> Option<[usize; 5]> {
    // [R102.8-1] The coverage line of design 102 has the counts of the map after the counts of the
    // lines: `changed nodes: N in M entries, K real edits, J not mapped`.
    if let Some((_, rest)) = line
        .trim_start()
        .strip_prefix("changed lines: ")
        .and_then(|rest| rest.split_once("; changed nodes: "))
    {
        let rest = rest.split("; control-flow changes: ").next().unwrap_or(rest);
        let (nodes, rest) = rest.split_once(" in ")?;
        let (entries, rest) = rest.split_once(" entries, ")?;
        let (real, rest) = rest.split_once(" real edits, ")?;
        let open = rest.strip_suffix(" not mapped")?;
        let number = |text: &str| text.trim().parse::<usize>().ok();
        return Some([number(nodes)?, number(entries)?, number(real)?, 0, number(open)?]);
    }
    let rest = line.trim_start().strip_prefix("changed nodes: ")?;
    // [R98.5-1] The control-flow part of the line has its own property (18).
    let rest = rest.split("; control-flow changes: ").next().unwrap_or(rest);
    let (nodes, rest) = rest.split_once(" in ")?;
    let (entries, rest) = rest.split_once(" entries; ")?;
    let (real, rest) = rest.split_once(" real edits (")?;
    let (stated, rest) = rest.split_once(" stated by the agent); ")?;
    let open = rest.strip_suffix(" not mapped")?;
    let number = |text: &str| text.trim().parse::<usize>().ok();
    Some([number(nodes)?, number(entries)?, number(real)?, number(stated)?, number(open)?])
}

/// [R98.5-1] The counts of the control-flow part of the coverage line (design 98): the changes in
/// the entries, the implicit ones, the ones that a transformation explains, and the changes in
/// the section of R92.4-1.
fn flow_counts(line: &str) -> Option<[usize; 4]> {
    let line = line.trim_start();
    let line = line
        .strip_prefix("changed lines: ")
        .and_then(|rest| rest.split_once("; changed nodes: "))
        .map_or(line, |(_, rest)| rest);
    let rest = line
        .strip_prefix("changed nodes: ")
        .unwrap_or(line)
        .split_once("; control-flow changes: ")?
        .1;
    let (entries, rest) = rest.split_once(" in entries (")?;
    let (inner, rest) = rest.split_once("), ")?;
    let implicit = inner.split(' ').next()?;
    let explained = inner.split_once(", ").and_then(|(_, rest)| rest.split(' ').next()).unwrap_or("0");
    let section = rest.strip_suffix(" in the section of R92.4-1")?;
    let number = |text: &str| text.trim().parse::<usize>().ok();
    Some([number(entries)?, number(implicit)?, number(explained)?, number(section)?])
}

/// Property 18 (R98.5-1, design 98): the control-flow map never hides a graph change. The full
/// text of the step lists each graph change `gI` with its entry: each number from 1 to the count
/// of the list is in exactly one line, each line names an entry of the step output (or the
/// section of R92.4-1 with no entry), and the counts of the lines are the counts of the coverage
/// line. `control_units` gives the count of the change lines of `status --verbose`.
fn control_map_problems(output: &str, full: &str, state: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let Some(counts) = output.lines().find_map(flow_counts) else {
        if full.contains("each control-flow change (of ") {
            problems.push(format!("{state}: the full text lists the control-flow changes, and the coverage line of the step output has no part `control-flow changes: …`"));
        }
        return problems;
    };
    let total = full.lines().find_map(|line| {
        line.trim_start()
            .strip_prefix("each control-flow change (of ")
            .and_then(|rest| rest.strip_suffix("):"))
            .and_then(|count| count.parse::<usize>().ok())
    });
    let Some(total) = total else {
        problems.push(format!(
            "{state}: the coverage line has the part `control-flow changes: …`, and the full text has no list of the control-flow changes"
        ));
        return problems;
    };
    let entries: BTreeSet<String> = output
        .lines()
        .map(str::trim_start)
        .filter_map(|line| line.strip_prefix("◆ ").and_then(|rest| rest.split(' ').next()))
        .map(str::to_string)
        .collect();
    let mut seen: BTreeMap<usize, usize> = BTreeMap::new();
    let mut found = [0usize; 4];
    for line in full.lines() {
        let Some(rest) = line.strip_prefix("      g") else { continue };
        let Some((number, tail)) = rest.split_once(' ') else { continue };
        let Ok(number) = number.parse::<usize>() else { continue };
        *seen.entry(number).or_default() += 1;
        let Some((_, entry)) = tail.rsplit_once("`: ") else {
            problems.push(format!("{state}: the control-flow change `g{number}` names no entry"));
            continue;
        };
        if entry.starts_with("no entry (R98.4-1)") {
            found[3] += 1;
            continue;
        }
        let Some(id) = entry.strip_prefix("in ").and_then(|rest| rest.split([' ', ',']).next()) else {
            problems.push(format!("{state}: the control-flow change `g{number}` names no entry: `{entry}`"));
            continue;
        };
        let named = output.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == id);
        if !entries.contains(id) && !named {
            problems.push(format!(
                "{state}: the control-flow change `g{number}` is in the entry {id}, and the step output has no such entry"
            ));
        }
        if entry.contains(" (R92.4-1)") {
            found[3] += 1;
            continue;
        }
        found[0] += 1;
        found[1] += usize::from(entry.contains(", implicit"));
        found[2] += usize::from(entry.contains(", explained by "));
    }
    let twice: Vec<usize> = seen.iter().filter(|(_, count)| **count > 1).map(|(number, _)| *number).collect();
    let missing: Vec<usize> = (1..=total).filter(|number| !seen.contains_key(number)).collect();
    let extra: Vec<usize> = seen.keys().filter(|number| **number == 0 || **number > total).copied().collect();
    if !twice.is_empty() || !missing.is_empty() || !extra.is_empty() {
        problems.push(format!(
            "{state}: each control-flow change must be in exactly one entry: two times {twice:?}, in no line {missing:?}, not a change {extra:?}"
        ));
    }
    if found != counts {
        problems.push(format!("{state}: the control-flow changes of the full text give the counts {found:?} (in entries, implicit, explained, in the section of R92.4-1), and the coverage line has {counts:?}"));
    }
    if counts[0] + counts[3] != total {
        problems.push(format!(
            "{state}: the coverage line has {} + {} control-flow changes, and the step has {total}",
            counts[0], counts[3]
        ));
    }
    problems
}

/// [R98.5-1] The count of the graph changes of `status --verbose`: the lines of the points and the
/// arrows of the first result of each body (design 60, R60.4-3). `None`: no control flow section.
fn control_units(text: &str) -> Option<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.starts_with("  control flow: ") && line.ends_with(['y', 's']))?;
    let mut count = 0;
    // The count of the result lines of the current body.
    let mut results = 0;
    for line in &lines[start + 1..] {
        if !line.starts_with("    ") {
            break;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("reached bodies: ") && !line.starts_with("     ") {
            break;
        }
        if !line.starts_with("     ") {
            results = 0;
        } else if line.starts_with("        ") && !line.starts_with("         ") {
            results += 1;
        } else if results == 1 && line.starts_with("          ") && ["+ ", "− ", "~ ", "moved "].iter().any(|start| trimmed.starts_with(start)) {
            count += 1;
        }
    }
    Some(count)
}

/// The kinds of the entries of the map (design 90).
const ENTRY_KINDS: &[&str] = &[
    "same code",
    "rename",
    "move",
    "replace",
    "add",
    "delete",
    "type change",
    "not mapped",
    "extract",
    "inline",
    "reorder",
];

/// Property 15 (R90.7-1, R90.7-2, R90.7-3; before: R79.1-1): the map of the diff never hides an
/// edit. The full text of the step (`semilla expand --step 0`) has the coverage line and one line
/// for each changed node with its number `nI`, its kind, and its entry:
/// - complete: each number from 1 to N is in exactly one line, each line names one entry of
///   the step output, and J is the count of the lines that are not mapped;
/// - checked: each entry of the step output has a kind, a source, and a check;
/// - minimal: a case with the line `refactor: yes` has zero real edits;
/// - the step output has the counts of the full text (unless the full text is the syntax tree
///   computed again, with no data of the compiler, R76.1-1).
fn map_problems(work: &mut Work, folder: &Path, output: &str, state: &str, refactor: bool) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    let Some(short) = output.lines().find_map(map_counts) else {
        problems.push(format!(
            "{state}: the step output has no coverage line `changed nodes: …` (or `changed lines: …; changed nodes: …`)"
        ));
        return Ok(problems);
    };
    let entries = checked_entries(output, state, &mut problems);
    // Minimal: a pure refactor has zero real edits.
    if refactor && short[2] != 0 {
        problems.push(format!("{state}: a pure refactor has {} real edit(s)", short[2]));
    }
    let run = work.semilla(folder, &["expand".to_string(), "--step".to_string(), "0".to_string()])?;
    let Some(full) = run.stdout.lines().find_map(map_counts) else {
        problems.push(format!("{state}: the full text has no coverage line `changed nodes: …`"));
        return Ok(problems);
    };
    // The full text of a step with no printed record on this machine is the syntax tree computed
    // again with no data of the compiler (R76.1-1): its map can differ, and it says so.
    let again = run.stdout.contains("this machine has no record of the output of step");
    if full != short && !again {
        problems.push(format!(
            "{state}: the counts of the step output {short:?} are not the counts of the full text {full:?}"
        ));
    }
    node_problems(output, &run.stdout, state, &entries, again, full, &mut problems);
    // Property 18 (R98.5-1): each graph change is in exactly one entry of the map.
    if !again {
        problems.extend(control_map_problems(output, &run.stdout, state));
    }
    Ok(problems)
}

/// The entries of the step output. Checked: each entry has a kind, a source, and a check:
/// `◆ fN KIND (SOURCE; RULE, …): TEXT`.
fn checked_entries(output: &str, state: &str, problems: &mut Vec<String>) -> BTreeSet<String> {
    let mut entries: BTreeSet<String> = BTreeSet::new();
    // [R106.21-2] The entries that a short reference names: each one is an entry of the output.
    let mut named: BTreeSet<String> = BTreeSet::new();
    for line in output.lines().map(str::trim_start).filter(|line| line.starts_with("◆ f")) {
        let rest = &line["◆ ".len()..];
        let Some((id, rest)) = rest.split_once(' ') else { continue };
        entries.insert(id.to_string());
        // [R94.3-2] [R94.4-3] A transformation whose parts depend on each other has the mark
        // "the order can matter" after its kind.
        let kind = ENTRY_KINDS.iter().find(|kind| {
            rest.starts_with(&format!("{kind} ("))
                || rest.starts_with(&format!("{kind}, syntax only ("))
                || rest.starts_with(&format!("{kind}, the order can matter ("))
        });
        // [R92.4-1] [R92.3-1] [R94.1-1] [R95.1-1] [R97.3-1] [R103.4-1] [R110.6-3] [R120.7-1] [R123-3] [R134-1] The rules
        // of designs 92, 94, 95, 97, 103, 110, 120, 123, and 134 check an entry too.
        let checked = rest.split_once("): ").is_some_and(|(head, _)| {
            head.contains("; R90.")
                || head.contains("; R92.")
                || head.contains("; R94.")
                || head.contains("; R95.")
                || head.contains("; R97.")
                || head.contains("; R103.")
                || head.contains("; R104.")
                || head.contains("; R110.")
                || head.contains("; R111.")
                || head.contains("; R120.")
                || head.contains("; R123-")
                || head.contains("; R134-")
                || head.split_once("; the same check as ").is_some_and(|(_, id)| {
                    named.insert(id.split([';', ' ']).next().unwrap_or("").to_string());
                    true
                })
        });
        if kind.is_none() || !checked {
            problems.push(format!(
                "{state}: the entry `{}` has no kind, no source, or no check",
                line.chars().take(120).collect::<String>()
            ));
        }
    }
    for id in named.difference(&entries) {
        problems.push(format!("{state}: a short reference names `{id}`, and the output has no such entry"));
    }
    entries
}

/// The problems of the node lines `nI` of the full text `stdout`: each node is in exactly one
/// entry of the step output, and the count of the nodes that are not mapped is `full[4]`.
fn node_problems(output: &str, stdout: &str, state: &str, entries: &BTreeSet<String>, again: bool, full: [usize; 5], problems: &mut Vec<String>) {
    let total = full[0];
    let mut seen: BTreeMap<usize, usize> = BTreeMap::new();
    let mut open = 0;
    for line in stdout.lines() {
        let Some(rest) = line.strip_prefix("      n") else { continue };
        let Some((number, tail)) = rest.split_once(' ') else { continue };
        let Ok(number) = number.parse::<usize>() else { continue };
        if !(tail.starts_with("mapped by claim ") || tail.starts_with("mapped by Semilla ") || tail.starts_with("not mapped ")) {
            continue;
        }
        open += usize::from(tail.starts_with("not mapped "));
        *seen.entry(number).or_default() += 1;
        // The kind and the entry follow the place of the node: `(FILE:LINE): KIND[, syntax only] in fN`.
        let found = tail.match_indices("): ").find_map(|(at, _)| {
            let rest = &tail[at + 3..];
            let name = ENTRY_KINDS.iter().find(|name| rest.starts_with(*name))?;
            let rest = rest[name.len()..].strip_prefix(", syntax only").unwrap_or(&rest[name.len()..]);
            Some(
                rest.strip_prefix(" in ")
                    .map(|entry| entry.split([':', ' ']).next().unwrap_or("").to_string()),
            )
        });
        let Some(entry) = found else {
            problems.push(format!("{state}: the node line `n{number}` has no kind"));
            continue;
        };
        // Each node is in one entry of the step output (an entry of a claim of `--claim` is its
        // result line).
        if let Some(entry) = entry.as_deref() {
            // A merged fact line names the other facts: `× 2 (also f3)`.
            let named = output.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == entry);
            if entry.starts_with('f') && !again && !entries.contains(entry) && !named {
                problems.push(format!(
                    "{state}: the node `n{number}` is in the entry {entry}, and the step output has no such entry"
                ));
            }
        } else if !again {
            problems.push(format!("{state}: the node `n{number}` is in no entry"));
        }
    }
    if open != full[4] {
        problems.push(format!(
            "{state}: {open} node line(s) are not mapped, and the coverage line has {}",
            full[4]
        ));
    }
    let twice: Vec<usize> = seen.iter().filter(|(_, count)| **count > 1).map(|(number, _)| *number).collect();
    let missing: Vec<usize> = (1..=total).filter(|number| !seen.contains_key(number)).collect();
    let extra: Vec<usize> = seen.keys().filter(|number| **number == 0 || **number > total).copied().collect();
    if !twice.is_empty() || !missing.is_empty() || !extra.is_empty() {
        problems.push(format!(
            "{state}: each changed node must be in exactly one entry: in two entries {twice:?}, in no entry {missing:?}, not a node {extra:?}"
        ));
    }
}

/// The problems of the control flow section of `status --verbose` (design 60, R60.4-6): the
/// count of the bodies, and for each result of a body, the counts of its summary and the lines
/// of its points and arrows (`+ KIND …`, `− KIND …`, `~ KIND …`, `+ arrow …`, `− arrow …`).
fn flow_problems(text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let Some(start) = lines
        .iter()
        .position(|line| line.starts_with("  control flow: ") && line.ends_with(['y', 's']))
    else {
        return problems;
    };
    let count: usize = lines[start]
        .trim_start_matches("  control flow: ")
        .split(' ')
        .next()
        .and_then(|word| word.parse().ok())
        .unwrap_or(usize::MAX);
    let mut bodies = 0;
    let mut index = start + 1;
    // The counts of one result: points added, removed, changed, arrows added, removed.
    let check = |head: &str, elements: &[&str], problems: &mut Vec<String>| {
        // R71.2-1: the counts end at the first `; ` (the words of the points that move between
        // the bodies of one item follow).
        let summary = head
            .split_once(": ")
            .map_or("", |(_, rest)| rest.split(" (in ").next().unwrap_or("").split("; ").next().unwrap_or(""));
        let mut want = [0usize; 5];
        let word = head.split([':', '(']).next().unwrap_or("").trim();
        for part in summary.split(", ") {
            let number = |text: &str| text.split(' ').next().and_then(|word| word.parse::<usize>().ok());
            if word == "graph added" || word == "graph removed" {
                let offset = usize::from(word != "graph added");
                if let Some(value) = number(part) {
                    if part.contains("point") {
                        want[offset] = value;
                    } else if part.contains("arrow") {
                        want[3 + offset] = value;
                    }
                }
                continue;
            }
            let arrow = part.ends_with("arrow") || part.ends_with("arrows");
            if let Some(rest) = part.strip_prefix('+') {
                want[if arrow { 3 } else { 0 }] += number(rest).unwrap_or(0);
            } else if let Some(rest) = part.strip_prefix('−') {
                want[if arrow { 4 } else { 1 }] += number(rest).unwrap_or(0);
            } else if part.contains(" changed ") || part.contains(" moved ") {
                // [R100.1-1] A point in a new order is a changed point of the counts.
                want[2] += number(part).unwrap_or(0);
            }
        }
        let mut have = [0usize; 5];
        for element in elements {
            // R71.2-1: a point that moves to a different body of its item is not in the counts
            // of a diff; a full graph counts each of its points.
            let moved = element.starts_with("moved ");
            let slot = if element.starts_with("+ arrow ") {
                3
            } else if element.starts_with("− arrow ") {
                4
            } else if element.starts_with("+ ") || (moved && word == "graph added") {
                0
            } else if element.starts_with("− ") || (moved && word == "graph removed") {
                1
            } else if element.starts_with("~ ") {
                2
            } else {
                continue;
            };
            have[slot] += 1;
        }
        if want != have {
            problems.push(format!(
                "the result `{head}` counts {want:?} (added, removed, changed points, added, removed arrows), and its lines give {have:?}"
            ));
        }
    };
    while index < lines.len() && lines[index].starts_with("    ") {
        let line = lines[index];
        // The part of the reached bodies (design 61.10) has its own property (11).
        if line.trim_start().starts_with("reached bodies: ") && !line.starts_with("     ") {
            break;
        }
        // The one line of the budget of the step (R61.14-6, R77.2-3) is not a body line.
        let stop = ["the equivalence check stopped", "the safety time limit stopped"]
            .iter()
            .any(|start| line.trim_start().starts_with(start));
        if stop {
            index += 1;
            continue;
        }
        if !line.starts_with("     ") {
            bodies += 1;
        } else if line.starts_with("        ") && !line.starts_with("         ") {
            let head = line.trim();
            let mut elements = Vec::new();
            let mut next = index + 1;
            while next < lines.len() && lines[next].starts_with("          ") {
                elements.push(lines[next].trim());
                next += 1;
            }
            check(head, &elements, &mut problems);
        }
        index += 1;
    }
    if bodies != count {
        problems.push(format!("the section counts {count} bodies, and it has {bodies} body lines"));
    }
    problems
}

fn empty_change(line: &str) -> Option<String> {
    const ARROW: &str = "` → `";
    line.match_indices(ARROW).find_map(|(at, _)| {
        let (left, right) = (&line[..at], &line[at + ARROW.len()..]);
        left.match_indices('`')
            .map(|(start, _)| &left[start + 1..])
            .find(|old| right.strip_prefix(old).is_some_and(|rest| rest.starts_with('`')))
            .map(str::to_string)
    })
}

/// The words of a command line of a shell with single quotes.
fn shell_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                quote = !quote;
                word.get_or_insert_default();
            }
            '\\' if !quote => word.get_or_insert_default().extend(chars.next()),
            ' ' if !quote => words.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// A Markdown text and a fact line with no escape of Markdown, for a compare.
fn no_escape(text: &str) -> String {
    text.replace('\\', "")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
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
                let suggested: BTreeMap<String, String> = semilla_normal::suggest_renames(&old_full_levels, &new_full_levels).into_iter().collect();
                INDEX_PAIRS.fetch_add(1, Ordering::SeqCst);
                for renames in [BTreeMap::new(), suggested] {
                    let full = semilla_normal::compare(&old_full_levels, &new_full_levels, &renames, &[]);
                    let by_index = semilla_normal::compare(&levels(old_index), &levels(new_index), &renames, &[]);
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
                .is_some_and(|name| ["step", "tag", "status", "review", "verify", "expand", "intent", "ui", "load"].contains(&name.as_str()))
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

/// The changed lines of the step from the test's own call of the line diff (design 55.8). A file
/// that is not UTF-8 text in a tree is not a text of the two trees: it has no changed line.
fn changed_lines(case: &Case, folder: &Path) -> Result<BTreeSet<Line>, String> {
    let repo = folder.join("repo");
    git(&repo, &["add", "-A"])?;
    let old = git(&repo, &["rev-parse", "HEAD^{tree}"])?.trim().to_string();
    let new = git(&repo, &["write-tree"])?.trim().to_string();
    let mut args: Vec<&str> = LINE_DIFF.to_vec();
    args.extend([old.as_str(), new.as_str()]);
    let diff = git(&repo, &args)?;
    let text_file = |file: &str| {
        [&case.old, &case.new]
            .iter()
            .all(|side| side.get(file).is_none_or(|bytes| std::str::from_utf8(bytes).is_ok()))
    };
    hunk_lines(&diff, &text_file)
}

/// The changed lines of the output of the line diff: each line of each side of each hunk.
fn hunk_lines(diff: &str, text_file: &dyn Fn(&str) -> bool) -> Result<BTreeSet<Line>, String> {
    let mut lines = BTreeSet::new();
    let (mut file, mut pending): (Option<String>, Option<String>) = (None, None);
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            file = None;
            pending = None;
        } else if let Some(path) = line.strip_prefix("--- ").filter(|_| file.is_none()) {
            // Git puts a tab after a path that has a space.
            pending = path.trim_end_matches('\t').strip_prefix("a/").map(str::to_string);
        } else if let Some(path) = line.strip_prefix("+++ ").filter(|_| file.is_none()) {
            file = path.trim_end_matches('\t').strip_prefix("b/").map(str::to_string).or(pending.take());
        } else if let Some(header) = line.strip_prefix("@@ -") {
            let name = file.clone().ok_or(format!("the hunk `{line}` has no file"))?;
            let (ranges, _) = header.split_once(" @@").ok_or(format!("the hunk `{line}` has no end"))?;
            let (old_range, new_range) = ranges.split_once(" +").ok_or(format!("the hunk `{line}` has no new range"))?;
            for (old_side, range) in [(true, old_range), (false, new_range)] {
                let (start, count) = range.split_once(',').unwrap_or((range, "1"));
                let (start, count): (usize, usize) = (
                    start.parse().map_err(|_| format!("the hunk `{line}`"))?,
                    count.parse().map_err(|_| format!("the hunk `{line}`"))?,
                );
                if text_file(&name) {
                    lines.extend((start..start + count).map(|number| (name.clone(), old_side, number)));
                }
            }
        }
    }
    Ok(lines)
}

fn line_text((file, old, line): &Line) -> String {
    format!("{file}:{}{line}", if *old { "-" } else { "" })
}

/// The path of the tree intent file of a step (design 137).
const TREE_INTENT: &str = ".semilla/intent/step.intent";

/// [R137-6] The rest of a case with a tree intent file: the same result in a second run, the
/// step after the step (the side `next`) in the expected text, and each command of the case.
/// `semilla status` works after an accepted step. [R138-8] [R141-1] Each reader of an accepted
/// step prints no typed statement, and the compare of each pair of bodies does not depend on the
/// form of the intent file (see `casetree`).
fn tree_case(work: &mut Work, case: &Case, (first, step): (&Path, &Run), mut text: String) -> Result<Outcome, String> {
    let second = work.copy("b")?;
    let again = work.step(&second, &case.options)?;
    if again != *step {
        work.fail(
            "same_result",
            format!("the second run is different:\n{}", difference(&step.text(), &again.text())),
        );
    }
    if step.code == 0 {
        NO_WORKER.with(|flag| flag.set(true));
        let status = work.semilla(first, &["status".to_string()]);
        NO_WORKER.with(|flag| flag.set(false));
        let status = status?;
        if status.code != 0 {
            work.fail("reader", format!("`semilla status` after the step fails:\n{}", status.text()));
        }
        let mut tree = casetree::TreeCase { work: &mut *work, first };
        let (readers, compiled) = (tree.reader_problems()?, tree.compiled_problems()?);
        for problem in readers {
            work.fail("typed_reader", problem);
        }
        for problem in compiled {
            work.fail("compiled_level", problem);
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
    work.patterns(case, &output)?;
    Ok(Outcome {
        failed: std::mem::take(&mut work.failed),
        text,
        runs: work.runs,
        positions: false,
        pass_b: None,
    })
}

/// The result of the checks of one case.
struct Outcome {
    /// The failed checks: the name and the message.
    failed: Vec<(&'static str, String)>,
    /// The result of the step, for the compare with the expected text.
    text: String,
    /// The count of the runs of the binary.
    runs: usize,
    /// True if the runner had an accepted step: only such a step shows its positions.
    positions: bool,
    /// [R106.11-1] The differences of property 20 (`None`: the step stops with an error).
    pass_b: Option<Vec<String>>,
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
    let mut text = step.text();
    let step_text = text.clone();
    let output = step.all();

    // The checks of the case.
    if case.exit.is_some_and(|exit| exit != step.code) {
        work.fail("exit", format!("the exit code is {}, the case wants {}", step.code, case.exit.unwrap()));
    }
    // [R137-6] A step with a tree intent file prints no fact: the properties of the typed output
    // do not apply to it. [R141-3] Its patterns read the step and the text of each command.
    if case.new.contains_key(TREE_INTENT) {
        return tree_case(&mut work, case, (&first, &step), text);
    }
    work.patterns(case, &output)?;

    // Property 10: a fact that the case marks `different` never gets "equivalent" (design 61,
    // R61.4-6). Its own result is the text before "; the body:".
    for problem in equivalence_problems(&output, &case.different) {
        work.fail("equivalence", problem);
    }

    // Property 11: a reached caller never shows a plain "equivalent" (design 61.10, R61.10-2).
    for problem in reach_problems(&output) {
        work.fail("reach", problem);
    }

    // Property 23: a guarantee is never an addition, a removal, or a move of compiled code
    // (design 111, R111.3-1).
    for problem in guarantee_problems(&output) {
        work.fail("guarantee", problem);
    }

    // Property 24: an entry or a body with equal MIR has no line of changed compiled code
    // (design 111, R111.8-3).
    for problem in equal_label_problems(&output) {
        work.fail("equal_label", problem);
    }

    // Property 25: the tag of an entry never contradicts a line of the entry (design 123,
    // R123-2), and code that no checked configuration compiles is never "syntax only" (R123-3).
    for problem in tag_problems(&output) {
        work.fail("tag", problem);
    }

    // Property 26: a line that holds a printed statement keeps the limit of a line (R132-9).
    for problem in statement_line_problems(&output) {
        work.fail("statement_line", problem);
    }

    // Property 2: no fact has an old text that is equal to its new text.
    for fact in facts(&output) {
        if let Some(side) = empty_change(&fact.head) {
            work.fail("empty_change", format!("the two sides of a fact are equal (`{side}`): {}", fact.head));
        }
    }

    // Property 14 (R76.1-1): each full-text command of the step works after the step (a stored
    // step, or a rejected step).
    let mut pass_b = None;
    if step.code != 2 {
        let state = if step.code == 0 {
            "after the stored step"
        } else {
            "after the rejected step"
        };
        for problem in full_text_problems(&mut work, &first, &output, state)? {
            work.fail("full_text", problem);
        }
        // Property 15 (R90.7-1 to R90.7-3): the map of the diff is complete, checked, and minimal.
        for problem in map_problems(&mut work, &first, &output, state, case.refactor)? {
            work.fail("ast_map", problem);
        }
        // Property 16 (R87.6-1): each printed template passes the check of the intent files.
        if step.code == 0 {
            for problem in template_problems(&mut work, &first, state)? {
                work.fail("templates", problem);
            }
        }
        // Property 17 (R97.8-1): each template of the closure form passes the check as it is.
        for problem in closure_template_problems(&mut work, &first, &output, state, step.code == 0)? {
            work.fail("closure_templates", problem);
        }
        for problem in method_hint_problems(&mut work, &first, &output, state, step.code == 0)? {
            work.fail("templates", problem);
        }
        for problem in removed_option_problems(&output, state) {
            work.fail("templates", problem);
        }
        // Property 19 (R102.8-1, R102.7-1): each changed line is in exactly one group, and the
        // remaining diff has the remaining lines.
        if step.code == 0 {
            for problem in partition_problems(&mut work, &first, &output, state)? {
                work.fail("partition", problem);
            }
        }
        // Property 21 (R106.22-1): each compiled difference has one class. Property 22
        // (R106.23-1): each mismatch of the map check is named.
        for problem in class_problems(&output, &case.must_match)? {
            work.fail("classes", problem);
        }
        // Property 23 (R119-10): the consequences of expanded code.
        for problem in expanded_problems(&output) {
            work.fail("consequences", problem);
        }
        // Property 20 (R106.11-1): pass B never changes the entries, the owners, and the
        // remaining diff of pass A.
        pass_b = Some(pass_b_problems(&mut work, &first, &case.options)?);
    }

    // Property 3: a second run in a new copy gives the same result.
    let second = work.copy("b")?;
    let again = work.step(&second, &case.options)?;
    if again != step {
        work.fail(
            "same_result",
            format!("the second run is different:\n{}", difference(&step_text, &again.text())),
        );
    }
    // Property 15 (R89.6-1): the stored path equals the full path. A check that takes the
    // phase results of design 89 from the store gives the output of a check that computes each
    // of them. An accepted step: `verify` in the first copy (its store has the results of the
    // step) and in the second copy with no database. A rejected step: the step again in the
    // first copy, and the first step (a new cache).
    for problem in stored_path_problems(&mut work, &first, &second, &step, &case.options)? {
        work.fail("stored_path", problem);
    }
    // Property 15, part 3 (R91.3-1): the result of each item from the store equals the result
    // of the full computation. The syntax data of each file of the new tree, with the parts of
    // the files of the old tree in the store, is the syntax data of a full load; a case with a
    // step after its step gives the output of that step with no database.
    for problem in stored_item_problems(case) {
        work.fail("stored_items", problem);
    }
    if !case.next.is_empty() && step.code == 0 {
        for problem in next_step_problems(&mut work, case)? {
            work.fail("next_step", problem);
        }
    }

    // The run with no option, for a case with options.
    let plain = if case.options.is_empty() {
        None
    } else {
        let folder = work.copy("d")?;
        Some(work.step(&folder, &[])?)
    };
    // A comment of a changed item is below the first fact of the item in the order of the
    // output (design 58.6), and a fact of the agent changes that order. Thus the comments are
    // not sub lines of the compare of the facts: they have their own compare.
    // [R92.5-1] The line "not stated" of an entry depends on the statements of the agent.
    // [R102.1-1] The state of an entry depends on the statements of the agent too (design 102).
    let state_line = |sub: &str| {
        [
            "not stated",
            "derived by Semilla",
            "guaranteed by Semilla",
            "proposed by Semilla",
            "stated by ",
            "remaining: ",
            "follows ",
            // [R119-10] The class of a difference of expanded code (a consequence or an open
            // line) depends on the state of its source entries.
            "expanded code: ",
        ]
        .iter()
        .any(|head| sub.starts_with(head))
    };
    let fact_set = |run: &Run| -> BTreeSet<(String, Vec<String>)> {
        facts(&run.all())
            .iter()
            .map(|fact| {
                (
                    fact_text(&fact.head),
                    comment_subs(&fact.subs).0.into_iter().filter(|sub| !state_line(sub)).collect(),
                )
            })
            .collect()
    };
    if case.same_facts
        && let Some(plain) = &plain
    {
        let (with, without) = (fact_set(&step), fact_set(plain));
        if step.code == 2 {
            // A form error is no result of a step: it has no fact set to compare.
            if !with.is_empty() {
                work.fail(
                    "same_facts",
                    "the step has a form error (exit 2), but its output has a fact line".to_string(),
                );
            }
        } else if with != without {
            let only = |a: &BTreeSet<(String, Vec<String>)>, b: &BTreeSet<(String, Vec<String>)>| {
                a.difference(b).fold(String::new(), |mut out, (text, subs)| {
                    let _ = write!(out, "\n      {text} {subs:?}");
                    out
                })
            };
            work.fail(
                "same_facts",
                format!(
                    "the facts with the options are not the facts with no option;\n    only with the options:{}\n    only with no option:{}",
                    only(&with, &without),
                    only(&without, &with)
                ),
            );
        } else if comments_of(&step.all()) != comments_of(&plain.all()) {
            work.fail(
                "same_facts",
                format!(
                    "the comments with the options are not the comments with no option:\n    with the options: {:?}\n    with no option: {:?}",
                    comments_of(&step.all()),
                    comments_of(&plain.all())
                ),
            );
        }
    }

    // Property 12 (design 62, R62.3-1): the new tree as a commit, and a tag after the commit.
    // The tag gives the facts of the step with no option.
    {
        let folder = work.copy("t")?;
        let repo = folder.join("repo");
        git(&repo, &["add", "-A"])?;
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "the change"])?;
        let tagged = work.semilla(&folder, &["tag".to_string()])?;
        // Property 14 (R76.1-1): each full-text command of the tag after the commit works after
        // the tag.
        if tagged.code != 2 {
            for problem in full_text_problems(&mut work, &folder, &tagged.all(), "after the tag after the commit")? {
                work.fail("full_text", problem);
            }
        }
        let base = plain.as_ref().unwrap_or(&step);
        // The one text that differs on purpose (R62.3-1): a spotlight with no reason is an open
        // item in the tag, not a cause to run the step again.
        // R76.1-1: a full-text command of the tag names the commit (`--commit SHORT`).
        let no_commit = |line: &str| {
            let mut out = line.to_string();
            while let Some(at) = out.find(" --commit ") {
                out = format!(
                    "{}{}",
                    &out[..at],
                    out[at + " --commit ".len()..].trim_start_matches(|c: char| c.is_ascii_hexdigit())
                );
            }
            out
        };
        let open_set = |run: &Run| -> BTreeSet<(String, Vec<String>)> {
            fact_set(run)
                .into_iter()
                .map(|(text, subs)| (no_commit(&text), subs.iter().map(|sub| no_commit(&open_spotlight(sub))).collect()))
                .collect()
        };
        if base.code != 2 && tagged.code == 2 {
            work.fail("after_commit", format!("the tag after the commit gives no result:\n{}", tagged.all()));
        } else if base.code != 2 && open_set(&tagged) != open_set(base) {
            let (with, without) = (open_set(&tagged), open_set(base));
            let only = |a: &BTreeSet<(String, Vec<String>)>, b: &BTreeSet<(String, Vec<String>)>| {
                a.difference(b).fold(String::new(), |mut out, (text, subs)| {
                    let _ = write!(out, "\n      {text} {subs:?}");
                    out
                })
            };
            work.fail(
                "after_commit",
                format!(
                    "the facts of the tag after the commit are not the facts of the step;\n    only in the tag:{}\n    only in the step:{}",
                    only(&with, &without),
                    only(&without, &with)
                ),
            );
        }
    }

    // Property 7: each comment with the mark "no edit in this step" is in the old tree and in
    // the new tree (design 58.11).
    for problem in comment_problems(&output, &case.old, &case.new) {
        work.fail("comments", problem);
    }

    // Property 5: a rejected step is not stored, and a false fact of the agent removes no fact
    // of Semilla.
    if step.code != 0 {
        let status = work.semilla(&first, &["status".to_string()])?;
        if !status.stdout.contains("no open change set") {
            work.fail(
                "agent_facts",
                format!(
                    "the step is rejected (exit {}), but `semilla status` shows a stored step:\n{}",
                    step.code, status.stdout
                ),
            );
        }
    }
    if let Some(plain) = &plain
        && output
            .lines()
            .any(|line| line.trim_start().starts_with("✗ fact ") && line.contains("of the agent is false"))
    {
        // The step with only the facts of the agent that hold: the command that the output
        // gives, or the step with no option. Each of its facts is a fact of the case.
        let command = output
            .lines()
            .find_map(|line| line.strip_prefix("run again (without the false fact): semilla "))
            .map(shell_words);
        let honest = match command {
            Some(args) if args.len() > 2 => {
                let folder = work.copy("f")?;
                work.semilla(&folder, &args)?
            }
            _ => plain.clone(),
        };
        let with: BTreeSet<String> = facts(&output).iter().map(|fact| fact_text(&fact.head)).collect();
        for fact in facts(&honest.all()) {
            if !with.contains(&fact_text(&fact.head)) {
                work.fail(
                    "agent_facts",
                    format!("a false fact of the agent removes a fact of Semilla: {}", fact.head),
                );
            }
        }
    }

    // The changed lines from the test's own call of the line diff.
    let diff_folder = work.copy("diff")?;
    let changed = changed_lines(case, &diff_folder)?;

    // Property 4: a tag that has each hunk changes no fact line and no gap line, and it gives
    // no note. A tag never replaces a fact.
    let files: BTreeSet<&str> = changed.iter().map(|(file, _, _)| file.as_str()).collect();
    if !files.is_empty() && files.iter().all(|file| !file.contains([',', '='])) && step.code != 2 {
        // A new line of the output with a tag is a line of the tag view (design 55.3), or the
        // command. Only a fact with no position is not in the tag: the tag has each hunk.
        const NO_POSITION: &str = "facts with no position (a tag selects changed lines; these facts have none): ";
        let folder = work.copy("c")?;
        let mut options = case.options.clone();
        // The form `--tag=…`: the name of a file can start with `-`.
        options.push(format!("--tag={}=whole", files.iter().copied().collect::<Vec<_>>().join(",")));
        let tagged = work.step(&folder, &options)?;
        let tagged_output = tagged.all();
        if tagged.code != step.code {
            work.fail("tags", format!("the exit code with a tag is {}, without it {}", tagged.code, step.code));
        }
        let sorted = |mut list: Vec<Block>| {
            for block in &mut list {
                // The comments have their own compare below: a tag changes the order of the
                // output, and a comment is below the first fact of its item (design 58.6).
                block.subs = comment_subs(&no_tag_subs(block)).0;
            }
            list.sort();
            list
        };
        for (name, with, without) in [
            ("fact", sorted(facts(&tagged_output)), sorted(facts(&output))),
            ("gap", sorted(gaps(&tagged_output)), sorted(gaps(&output))),
        ] {
            if with != without {
                let show = |list: &[Block]| {
                    list.iter().fold(String::new(), |mut out, block| {
                        let _ = writeln!(out, "{}", block.head);
                        for sub in &block.subs {
                            let _ = writeln!(out, "    {sub}");
                        }
                        out
                    })
                };
                work.fail(
                    "tags",
                    format!("a tag changes a {name} line:\n{}", difference(&show(&without), &show(&with))),
                );
            }
        }
        if comments_of(&tagged_output) != comments_of(&output) {
            work.fail(
                "tags",
                format!(
                    "a tag changes a comment of a changed item:\n    with the tag: {:?}\n    without it: {:?}",
                    comments_of(&tagged_output),
                    comments_of(&output)
                ),
            );
        }
        for problem in comment_problems(&tagged_output, &case.old, &case.new) {
            work.fail("comments", format!("with a tag: {problem}"));
        }
        let no_position = tagged_output.lines().any(|line| line.trim().starts_with(NO_POSITION));
        let known: BTreeSet<&str> = output.lines().map(str::trim).collect();
        for line in tagged_output.lines().map(str::trim).filter(|line| !known.contains(line)) {
            let of_tag = [
                "tags of the agent (",
                "tag `whole` (",
                "tag: `whole`",
                "tags: `whole`",
                "facts, in the groups of the tags below: ",
                NO_POSITION,
                "run again",
                "correct the intent file ",
            ]
            .iter()
            .any(|start| line.starts_with(start))
                || (line == "not in a tag" && no_position);
            let note =
                ["in part", "also in this tag", "✗ tag"].iter().any(|note| line.contains(note)) || (line.contains("not in a tag") && !no_position);
            if !of_tag || note {
                work.fail("tags", format!("a tag gives a new line: {line}"));
            }
        }
    }

    // An accepted step for the reader and for the positions: the step of the case, or the
    // step with the reasons that the output asks for.
    let mut accepted = (step.code == 0).then(|| (first.clone(), step.clone()));
    let (mut last_output, mut args) = (output.clone(), {
        let mut args = vec!["step".to_string(), "the change".to_string()];
        args.extend(case.options.iter().cloned());
        args
    });
    for round in 0..3 {
        if accepted.is_some() || step.code != 1 {
            break;
        }
        // The command that the output gives (with each reason), or the last command. Then the
        // options that the gap list asks for.
        let again = last_output
            .lines()
            .rev()
            .find(|line| line.starts_with("run again") && line.contains(": semilla step "))
            .and_then(|line| line.split_once(": semilla "))
            .map(|(_, command)| shell_words(&command.replace("<why>", "the reason of the test")));
        let mut next = again.unwrap_or_else(|| args.clone());
        if let Some(more) = last_output
            .lines()
            .find_map(|line| line.trim().strip_prefix("to state them, add these options to the command of the step: "))
        {
            next.extend(shell_words(&more.replace("=TEXT'", "=the text of the test'")));
        }
        if next == args {
            break;
        }
        let folder = work.copy(&format!("e{round}"))?;
        let run = work.semilla(&folder, &next)?;
        (last_output, args) = (run.all(), next);
        if run.code == 0 {
            accepted = Some((folder, run));
        }
    }

    // Property 1: the cover. The count of the cover line is the count of the changed lines.
    // Each flagged line is a changed line. For an accepted step, each changed line is in the
    // position of a fact, or it is flagged.
    let cover = output
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("cover: ") || line.starts_with("! cover: "));
    let flagged_of = |text: &str| -> Result<BTreeSet<Line>, String> {
        match text
            .lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix("! changed lines with no fact: "))
        {
            Some(list) => Ok(position_lines(list)?.into_iter().collect()),
            None => Ok(BTreeSet::new()),
        }
    };
    let flagged = flagged_of(&output)?;
    if step.code != 2 {
        let words: Vec<&str> = cover.unwrap_or("").split(' ').collect();
        let number = |before: &str| {
            words
                .iter()
                .position(|word| *word == before)
                .and_then(|at| words.get(at + 1))
                .and_then(|word| word.parse::<usize>().ok())
        };
        let (count, missing) = match cover {
            None => (0, 0),
            Some(line) if line.starts_with('!') => (number("the").unwrap_or(usize::MAX), number("cover:").unwrap_or(usize::MAX)),
            Some(_) => (number("the").unwrap_or(usize::MAX), 0),
        };
        if count != changed.len() {
            work.fail(
                "cover",
                format!(
                    "the cover line counts {count} changed line(s), the line diff of the test has {}: {}",
                    changed.len(),
                    cover.unwrap_or("(no cover line)")
                ),
            );
        }
        if missing != flagged.len() {
            work.fail(
                "cover",
                format!(
                    "the cover line counts {missing} line(s) with no fact, the flagged list has {}",
                    flagged.len()
                ),
            );
        }
        for line in flagged.difference(&changed) {
            work.fail("cover", format!("the flagged line {} is not a changed line", line_text(line)));
        }
        if let Some(line) = output.lines().map(str::trim).find(|line| line.starts_with("hunks: `git diff "))
            && !line.ends_with(" <TREE> <TREE>`")
        {
            work.fail("cover", format!("the hunk line does not end with the two trees: {line}"));
        }
    }
    // The positions are a part of the expected text. Only a stored step shows them.
    text.push_str("=== positions\n");
    if accepted.is_none() {
        text.push_str("none: the runner has no accepted step for this case\n");
    }
    if let Some((folder, run)) = &accepted {
        let status = work.semilla(folder, &["status".to_string(), "--verbose".to_string()])?;
        if step.code != 0 {
            let words: Vec<String> = args
                .iter()
                .map(|word| {
                    if word.chars().all(|c| c.is_alphanumeric() || "-_=./:".contains(c)) {
                        word.clone()
                    } else {
                        format!("'{}'", word.replace('\'', "'\\''"))
                    }
                })
                .collect();
            let _ = writeln!(text, "the step is not accepted; the positions are from: semilla {}", words.join(" "));
        }
        for fact in facts(&status.stdout) {
            let lines = fact
                .subs
                .iter()
                .find(|sub| sub.starts_with("lines: "))
                .map_or("no position", String::as_str);
            let _ = write!(text, "{}\n    {lines}\n", fact.head);
        }
        let flagged = flagged_of(&run.all())?;
        let mut in_fact: BTreeSet<Line> = BTreeSet::new();
        for fact in facts(&status.stdout) {
            for list in fact.subs.iter().filter_map(|sub| sub.strip_prefix("lines: ")) {
                in_fact.extend(position_lines(list)?);
            }
        }
        let open: Vec<String> = changed
            .iter()
            .filter(|line| !in_fact.contains(*line) && !flagged.contains(*line))
            .map(line_text)
            .collect();
        if !open.is_empty() {
            work.fail(
                "cover",
                format!(
                    "{} changed line(s) are in no fact position and not in the flagged list: {}",
                    open.len(),
                    open.join(", ")
                ),
            );
        }
        let wide: Vec<String> = in_fact.difference(&changed).map(line_text).collect();
        if !wide.is_empty() {
            work.fail(
                "cover",
                format!("{} line(s) of a fact position are not changed lines: {}", wide.len(), wide.join(", ")),
            );
        }

        // [R118-5] The output of each command of the case is a part of the expected text.
        case.commands.iter().try_for_each(|command| -> Result<(), String> {
            let args: Vec<String> = command.split_whitespace().map(str::to_string).collect();
            let _ = write!(text, "=== command semilla {command}\n{}", work.semilla(folder, &args)?.text());
            Ok(())
        })?;
        // Property 6: the reader. `status --verbose` and the Markdown review have each fact
        // line of the accepted step.
        let report = folder.join("review.md");
        let review = work.semilla(folder, &["review".to_string(), "--md".to_string(), report.to_string_lossy().to_string()])?;
        let markdown = no_escape(&std::fs::read_to_string(&report).unwrap_or_default());
        let status_lines: BTreeSet<&str> = status.stdout.lines().map(str::trim).collect();
        for fact in facts(&run.all()) {
            if !status_lines.contains(fact.head.as_str()) {
                work.fail("reader", format!("`status --verbose` does not have the fact line: {}", fact.head));
            }
            let line = no_escape(fact.head.strip_prefix("◆ ").unwrap_or(&fact.head));
            if review.code != 0 || !markdown.contains(&line) {
                work.fail(
                    "reader",
                    format!("the Markdown review (exit {}) does not have the fact line: {}", review.code, fact.head),
                );
            }
        }
        for fact in facts(&status.stdout) {
            if let Some(side) = empty_change(&fact.head) {
                work.fail(
                    "empty_change",
                    format!("the two sides of a fact of `status --verbose` are equal (`{side}`): {}", fact.head),
                );
            }
        }
        // The reader has each comment of the accepted step (design 58.9), and property 7 holds
        // for the text of `status --verbose`.
        if comments_of(&status.stdout) != comments_of(&run.all()) {
            work.fail(
                "reader",
                format!(
                    "the comments of `status --verbose` are not the comments of the step:\n    status: {:?}\n    the step: {:?}",
                    comments_of(&status.stdout),
                    comments_of(&run.all())
                ),
            );
        }
        for problem in comment_problems(&status.stdout, &case.old, &case.new) {
            work.fail("comments", format!("`status --verbose`: {problem}"));
        }
        // Property 8: each token of a line of the rule of the equal tokens is in the item of
        // the other tree (design 59, B-e).
        for problem in equal_token_problems(&status.stdout, &case.old, &case.new) {
            work.fail("equal_tokens", format!("`status --verbose`: {problem}"));
        }
        // Property 9: each changed point and each arrow that is not shared of the graph of a
        // body is in a line of `status --verbose` (design 60, R60.4-6).
        for problem in flow_problems(&status.stdout) {
            work.fail("control_flow", format!("`status --verbose`: {problem}"));
        }
        // Property 18 (R98.5-1): the coverage line counts each graph change of `status --verbose`.
        if let (Some(units), Some(counts)) = (control_units(&status.stdout), run.all().lines().find_map(flow_counts))
            && units != counts[0] + counts[3]
        {
            work.fail(
                "control_map",
                format!(
                    "`status --verbose` has {units} graph change line(s), and the coverage line counts {} + {}",
                    counts[0], counts[3]
                ),
            );
        }
        for comment in facts(&run.all()).iter().flat_map(|fact| comment_subs(&fact.subs).1) {
            let lines = std::iter::once(&comment.head).chain(comment.text.iter().flatten());
            for line in lines.filter(|line| !markdown.contains(no_escape(line).trim())) {
                work.fail(
                    "reader",
                    format!("the Markdown review does not have the line `{line}` of the comment: {}", comment.head),
                );
            }
        }
    }
    // Property 14 (R76.1-1): after `semilla tag` of the stored step, each full-text command of
    // the step and of the tag still works. The tag closes the change set, so this check is the
    // last use of the folder of the step.
    if step.code == 0 && !full_text_commands(&output).is_empty() {
        let repo = first.join("repo");
        git(&repo, &["add", "-A"])?;
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "the change"])?;
        let tag = work.semilla(&first, &["tag".to_string()])?;
        if tag.code == 0 {
            for problem in full_text_problems(&mut work, &first, &format!("{output}\n{}", tag.all()), "after `semilla tag`")? {
                work.fail("full_text", problem);
            }
        }
    }
    Ok(Outcome {
        failed: work.failed,
        text,
        runs: work.runs,
        positions: accepted.is_some(),
        pass_b,
    })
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
    let mut no_positions: Vec<&str> = Vec::new();
    let mut pass_b = PassB::read();
    for (index, result) in results {
        let case = cases[index];
        let Outcome {
            mut failed,
            text,
            runs: count,
            positions,
            pass_b: differences,
        } = match result {
            Ok(result) => result,
            Err(error) => {
                problems.push(format!("{}: the runner cannot run the case: {error}", case.id));
                continue;
            }
        };
        runs += count;
        if !positions {
            no_positions.push(case.id.as_str());
        }
        if let Some(problem) = pass_b.result(&case.id, differences, write) {
            failed.push(("pass_b_off", problem));
        }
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
    pass_b.finish(write);
    println!(
        "no accepted step, so no check of the fact positions, for {} case(s): {}",
        no_positions.len(),
        no_positions.join(", ")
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

/// Prints the counts of the checks of properties 15 and 17 that a case can skip.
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
    println!(
        "property 17 (the closure templates, R97.8-1): {} template(s) checked as they are",
        CLOSURE_TEMPLATES.load(Ordering::SeqCst)
    );
    println!(
        "property 17 (the printed forms, R130-5): {} statement(s) pasted; by method (pasted, with the wanted result): {}",
        METHOD_HINTS.load(Ordering::SeqCst),
        PRINTED_FORMS
            .iter()
            .map(|(name, printed, held)| format!("{name} {}/{}", printed.load(Ordering::SeqCst), held.load(Ordering::SeqCst)))
            .collect::<Vec<_>>()
            .join(", ")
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
    let text = "note: a note\noption: --same\noption: rename a b\nexit: 1\nmust_match: x+\nknown_failure: cover: the cause\n=== both Cargo.toml\n[package]\n=== old a.rs\n=== old b.rs (no line end at the end)\nfn b() {}\n=== new a.rs (each line ends with CR LF)\nfn a() {}\n\n=== new c.bin (base64)\n/wA=\n=== expected\nexit: 1\n=== old not a section\n";
    let case = Case::parse("g/n", Path::new("n.case"), text).unwrap();
    assert_eq!(case.options, ["--same", "rename a b"]);
    assert_eq!((case.exit, case.must_match.len(), case.same_facts), (Some(1), 1, false));
    assert_eq!(case.known, [("cover".to_string(), "the cause".to_string())]);
    assert_eq!(
        case.old.iter().map(|(path, bytes)| (path.as_str(), bytes.as_slice())).collect::<Vec<_>>(),
        [("Cargo.toml", &b"[package]\n"[..]), ("a.rs", &b""[..]), ("b.rs", &b"fn b() {}"[..])]
    );
    assert_eq!(
        case.new.iter().map(|(path, bytes)| (path.as_str(), bytes.as_slice())).collect::<Vec<_>>(),
        [
            ("Cargo.toml", &b"[package]\n"[..]),
            ("a.rs", &b"fn a() {}\r\n\r\n"[..]),
            ("c.bin", &b"\xff\x00"[..])
        ]
    );
    assert_eq!(case.expected.as_deref(), Some("exit: 1\n=== old not a section\n"));
    // A line that the runner does not know is an error: a wrong key never turns a check off.
    for bad in [
        "exits: 1\n=== old a.rs\n",
        "known_failure: cover\n=== old a.rs\n",
        "known_failure: speed: slow\n=== old a.rs\n",
        "=== left a.rs\n",
        "=== old a.rs\n=== old a.rs\n",
        "note: no file\n",
    ] {
        assert!(Case::parse("g/n", Path::new("n.case"), bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_helpers_of_the_properties_read_the_output() {
    let line = "  map check: 3 compiled difference(s): 1 direct, 1 indirect, 1 with no cause in the source; 0 mismatch(es)";
    assert_eq!(class_problems(line, &[]), Ok(Vec::new()));
    let unknown = "  map check: 2 compiled difference(s): 1 direct, 0 indirect, 0 with no cause in the source; 1 mismatch(es)\n  ! map check mismatch (part 2, a line matched with a wrong kind): `a::f`";
    assert_eq!(class_problems(unknown, &[]).unwrap().len(), 1);
    assert_eq!(class_problems(unknown, &["mismatch .*`a::f`".to_string()]), Ok(Vec::new()));
    // Negative: the counts do not sum, and a count with no mismatch line.
    assert_eq!(
        class_problems(
            "  map check: 3 compiled difference(s): 1 direct, 0 indirect, 0 with no cause in the source; 0 mismatch(es)",
            &[]
        )
        .unwrap()
        .len(),
        1
    );
    assert_eq!(
        class_problems(
            "  map check: 1 compiled difference(s): 0 direct, 0 indirect, 0 with no cause in the source; 1 mismatch(es)",
            &[]
        )
        .unwrap()
        .len(),
        1
    );
    assert_eq!(
        empty_change("◆ f1 derived: changed macro call `t!( A = 1, )` → `t!( A = 1, )` (makes items) [declaration]").as_deref(),
        Some("t!( A = 1, )")
    );
    assert_eq!(
        empty_change("◆ f1 derived: changed `a` → `b`, changed `c` → `c` [x]").as_deref(),
        Some("c")
    );
    assert_eq!(empty_change("◆ f1 derived: changed `a` → `a b` and `x` → `y` [semantics]"), None);
    assert_eq!(
        position_lines("a.rs:3-4, a.rs:-9, b c.rs:1").unwrap(),
        [
            ("a.rs".to_string(), false, 3),
            ("a.rs".to_string(), false, 4),
            ("a.rs".to_string(), true, 9),
            ("b c.rs".to_string(), false, 1)
        ]
    );
    assert!(position_lines("a.rs").is_err());
    assert_eq!(
        open_spotlight("    ! spotlight of f1, f2: a cfg; it needs a reason: --reason 'a::b=…'"),
        "    ! spotlight of f1, f2: a cfg; open: no reason given"
    );
    assert_eq!(
        open_spotlight("    spotlight: a cfg; reason: \"x\""),
        "    spotlight: a cfg; reason: \"x\""
    );
    assert_eq!(
        shell_words("step 'the change' --reason 'a::b=it'\\''s <why>' x"),
        ["step", "the change", "--reason", "a::b=it's <why>", "x"]
    );
    assert_eq!(
        fact_text("◆ f12 stated: 2 site(s): changed `a` → `b` [semantics]"),
        "2 site(s): changed `a` → `b` [semantics]"
    );
    let text = "  head:\n  ◆ f1 derived: one [docs]\n      in: a\n      lines: a.rs:1\n  ◆ f2 derived: two [docs]\n  not stated: 1 item(s)\n  ? 1 place\n      in: b\n";
    assert_eq!(
        facts(text),
        [
            Block {
                head: "◆ f1 derived: one [docs]".into(),
                subs: vec!["in: a".into(), "lines: a.rs:1".into()]
            },
            Block {
                head: "◆ f2 derived: two [docs]".into(),
                subs: vec![]
            }
        ]
    );
    assert_eq!(gaps(text).len(), 2);
    let diff = "diff --git a/a b.rs b/a b.rs\nindex 1..2 100644\n--- a/a b.rs\t\n+++ b/a b.rs\t\n@@ -3,0 +4,2 @@ fn f() {\n+x\n+--- a/not a file\n@@ -9 +11 @@\n-y\n+z\ndiff --git a/new.rs b/new.rs\nnew file mode 100644\n--- /dev/null\n+++ b/new.rs\n@@ -0,0 +1 @@\n+n\ndiff --git a/gone.rs b/gone.rs\ndeleted file mode 100644\n--- a/gone.rs\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-g\n-h\ndiff --git a/raw.bin b/raw.bin\n--- a/raw.bin\n+++ b/raw.bin\n@@ -1 +1 @@\n-r\n+s\n";
    let lines: Vec<String> = hunk_lines(diff, &|file| file != "raw.bin").unwrap().iter().map(line_text).collect();
    assert_eq!(
        lines,
        ["a b.rs:4", "a b.rs:5", "a b.rs:11", "a b.rs:-9", "gone.rs:-1", "gone.rs:-2", "new.rs:1"]
    );
    assert!(hunk_lines("@@ -1 +1 @@\n", &|_| true).is_err());
    let folder = Path::new("/tmp/x");
    assert_eq!(
        normal("base `1ea5d28`: /tmp/x/repo/a 62b58cee548ee0eeb2e6e08b7968d0dd20c28424 deadbeef", folder),
        "base `<COMMIT>`: <REPO>/a <TREE> deadbeef"
    );
}

/// Design 59, B-e, property 8. A true line gives no problem. A line with a token that the item
/// of the other tree does not have gives a problem.
/// [R106.11-1] Property 20: the same view gives no problem; a node in another entry, a node with
/// another owner, a new node, and another remaining diff each give a problem.
#[test]
fn the_twentieth_property_finds_a_node_in_another_entry_and_another_owner() {
    let full = "    each changed node (of 3):\n      n1 mapped by Semilla (a pair at one place) [R79.3-1]: changed statement `a::f/S1` (src/lib.rs:2): replace in f1\n      n2 mapped by claim a1 [R79.2-3]: changed expression `a::f/tail` (src/lib.rs:3): replace in f1\n      n3 not mapped [R90.6-1]: added fn `a::g` (src/lib.rs:5): add in f2\n";
    let remaining = "@@ -5,0 +5,1 @@\n+fn g() {}\n";
    let view = pass_a_view(full, remaining);
    assert_eq!(view.nodes, Some(3));
    assert_eq!(view.owners.get(&2).map(String::as_str), Some("claim a1"));
    assert_eq!(view.entries, BTreeSet::from([vec![1, 2], vec![3]]));
    assert_eq!(view.remaining.len(), 2);
    assert_eq!(pass_b_differences(&view, &pass_a_view(full, remaining)), Vec::<String>::new());
    // Negative: the entries split, the owner of n2 is Semilla, and the remaining diff is empty.
    let alone = full
        .replace("replace in f1\n      n2 mapped by claim a1", "replace in f1\n      n2 mapped by Semilla")
        .replacen("replace in f1\n      n3", "replace in f3\n      n3", 1);
    let problems = pass_b_differences(&view, &pass_a_view(&alone, ""));
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems[0].contains("n2: claim a1 / Semilla"), "{problems:?}");
    assert!(problems[1].contains("with pass B {n1 n2}; with no pass B {n1} {n2}"), "{problems:?}");
    assert!(problems[2].contains("2 line(s) with pass B, 0 with no pass B"), "{problems:?}");
    // Negative: one more node.
    let more = full.replace("(of 3)", "(of 4)");
    assert!(pass_b_differences(&view, &pass_a_view(&more, remaining))[0].contains("Some(3) with pass B and Some(4)"));
}

/// [R110.4-1] Property 20 compares the result of each statement too: the same result with pass
/// B and with no pass B passes, another result fails with the kind "result".
#[test]
fn the_twentieth_property_finds_a_statement_with_another_result() {
    let block = |result: &str| {
        format!(
            "  what each statement proves:\n  s.rewritten at .semilla/intent/step.rs:3 (group `g`, a1): {result}; only it explains 2 changed line(s): src/lib.rs:2\n  check: the closure pair fits 1 site(s)\n  judgment: equal code\n"
        )
    };
    let full = pass_a_view(&block("the form holds"), "");
    assert_eq!(
        full.results.get("s.rewritten at .semilla/intent/step.rs:3").map(String::as_str),
        Some("the form holds")
    );
    assert_eq!(full.results.len(), 1, "{:?}", full.results);
    // A line of an entry below the block is no statement.
    let more = format!(
        "{}  ◆ f1 inline (a1; R94.2-1, the MIR at `shop::total/tail` (x): y) [semantics]\n  the types at the sites: `a` (`T` = `u32`): z\n",
        block("the form holds")
    );
    assert_eq!(pass_a_view(&more, "").results, full.results);
    assert_eq!(
        pass_b_differences(&full, &pass_a_view(&block("the form holds"), "")),
        Vec::<String>::new()
    );
    let problems = pass_b_differences(&full, &pass_a_view(&block("pending"), ""));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("s.rewritten at .semilla/intent/step.rs:3: the form holds / pending"),
        "{problems:?}"
    );
}

/// [R134-6] A claim that the full run finds false by an error of the compiler in the intent file
/// is "stated" with no pass B: property 20 accepts this one difference. Another result with no
/// pass B, or a false result with another cause, still fails.
#[test]
fn the_twentieth_property_accepts_a_stated_claim_at_an_error_of_the_compiler_only() {
    let block = |result: &str, cause: &str| {
        format!(
            "  what each statement proves:\n  #[same(depot::over)] fn over at .semilla/intent/step.rs:3 (i1): {result}; only it explains 0 changed line(s)\n  {cause}\n"
        )
    };
    let error = "cause: the compiler gives an error at this statement: error[E0425]: cannot find function `ovr`";
    let full = pass_a_view(&block("false", error), "");
    assert_eq!(
        full.compiler_errors,
        BTreeSet::from(["#[same(depot::over)] fn over at .semilla/intent/step.rs:3".to_string()])
    );
    let stated = pass_a_view(&block("stated", "check: the anchors of the claim place it (R134-3)"), "");
    assert!(stated.compiler_errors.is_empty());
    assert_eq!(pass_b_differences(&full, &stated), Vec::<String>::new());
    // Negative: the form holds with no pass B.
    let holds = pass_a_view(&block("the form holds", ""), "");
    assert_eq!(pass_b_differences(&full, &holds).len(), 1);
    // Negative: a false claim with the cause of the compiled check.
    let compiled = pass_a_view(
        &block(
            "false",
            "check: the anchors of the claim place it (R134-3); the compiled check: the claim is false",
        ),
        "",
    );
    assert_eq!(pass_b_differences(&compiled, &stated).len(), 1);
}

/// [R106.11-1] The known list of property 20 only gets shorter: a new difference fails, a case of
/// the list that passes fails, a case of the list that still differs passes, and a write run
/// gives no problem.
#[test]
fn the_known_list_of_the_twentieth_property_only_gets_shorter() {
    let mut list = PassB {
        known: BTreeSet::from(["g/old".to_string(), "g/fixed".to_string()]),
        failing: BTreeMap::new(),
        passing: BTreeSet::new(),
    };
    let differs = || Some(vec!["the entries differ: …".to_string()]);
    assert!(
        list.result("g/new", differs(), false)
            .is_some_and(|text| text.contains("pass B changes pass A"))
    );
    assert!(
        list.result("g/fixed", Some(Vec::new()), false)
            .is_some_and(|text| text.contains("passes property 20 now"))
    );
    assert_eq!(list.result("g/old", differs(), false), None);
    assert_eq!(list.result("g/error", None, false), None);
    assert_eq!(list.result("g/new2", differs(), true), None);
    assert_eq!(list.failing.get("g/old").map(String::as_str), Some("entries"));
}

// rule+ R59.2-5
// rule- R59.2-5
#[test]
fn the_eighth_property_finds_a_token_that_the_other_item_does_not_have() {
    let tree = |text: &str| -> BTreeMap<String, Vec<u8>> { [("src/lib.rs".to_string(), text.as_bytes().to_vec())].into_iter().collect() };
    let old = tree("pub fn f() -> u32 {\n    g(\n        1,\n        2,\n    )\n}\n");
    let new = tree("pub fn f() -> u32 {\n    g(1, 2)\n}\n");
    assert_eq!(simple_tokens("    g(1, \"a b\"),"), ["g", "(", "1", "\"a b\"", ")"]);
    let good = "  equal tokens: in `depot::f` (old lines 1-6 of `src/lib.rs`, new lines 1-3 of `src/lib.rs`): src/lib.rs:2, src/lib.rs:-2-5\n";
    assert_eq!(equal_token_problems(good, &old, &new), Vec::<String>::new());
    // A token that the new item does not have.
    let changed = tree("pub fn f() -> u32 {\n    g(1, 3)\n}\n");
    let problems = equal_token_problems(good, &old, &changed);
    assert!(problems.iter().any(|problem| problem.contains("`2`")), "{problems:#?}");
    // A count: the old line has the token two times.
    let twice = tree("pub fn f() -> u32 {\n    g(1, 1)\n}\n");
    let problems = equal_token_problems(
        "  equal tokens: in `depot::f` (old lines 1-3 of `src/lib.rs`, new lines 1-6 of `src/lib.rs`): src/lib.rs:-2\n",
        &twice,
        &old,
    );
    assert!(problems.iter().any(|problem| problem.contains("`1`")), "{problems:#?}");
    // A line of a different form.
    assert_eq!(equal_token_problems("  equal tokens: in `depot::f`: src/lib.rs:2\n", &old, &new).len(), 1);
}

// rule+ R98.5-1
// rule- R98.5-1
#[test]
fn the_eighteenth_property_finds_a_control_flow_change_in_two_lines_and_a_wrong_count() {
    let output = "  changed nodes: 1 in 2 entries; 1 real edits (0 stated by the agent); 0 not mapped; control-flow changes: 2 in entries (1 implicit), 1 in the section of R92.4-1\n  ◆ f1 add (Semilla; R90.2-3, 1 new MIR element): added `if`\n  ◆ f2 replace (Semilla; R92.4-1, no node and no changed line of its own): the compiled code\n";
    let full = "    each control-flow change (of 3):\n      g1 + branch `x > 3` (src/lib.rs:2) in `demo::f`: in f1\n      g2 + check `overflow: a + b` (src/lib.rs:2) in `demo::f`: in f1, implicit\n      g3 − arrow entry (src/lib.rs:-1) → return (src/lib.rs:-2) in `demo::f`: in f2 (R92.4-1), implicit\n";
    assert_eq!(flow_counts(output.lines().next().unwrap()), Some([2, 1, 0, 1]));
    assert!(
        control_map_problems(output, full, "after").is_empty(),
        "{:?}",
        control_map_problems(output, full, "after")
    );
    // The negative cases: a change in two lines, a change in no line, an entry that the step
    // output does not have, and counts that are not the counts of the coverage line.
    let twice = full.replace("g3 −", "g2 −");
    assert!(
        control_map_problems(output, &twice, "after")
            .iter()
            .any(|problem| problem.contains("exactly one entry"))
    );
    let other = full.replace("in f1, implicit", "in f9, implicit");
    assert!(
        control_map_problems(output, &other, "after")
            .iter()
            .any(|problem| problem.contains("no such entry"))
    );
    let counts = full.replace("in f1, implicit", "in f1");
    assert!(
        control_map_problems(output, &counts, "after")
            .iter()
            .any(|problem| problem.contains("the coverage line has"))
    );
    let verbose = "  control flow: 1 body\n    demo::f (src/lib.rs:1): graph changes: +1 branch, +1 check, −1 arrow\n        graph changes: +1 branch, +1 check, −1 arrow\n          + branch `x > 3` (src/lib.rs:2)\n          + check `overflow: a + b` (src/lib.rs:2)\n          − arrow entry (src/lib.rs:-1) → return (src/lib.rs:-2)\n          = branch `w > 3` → `level > 3` (src/lib.rs:-3, src/lib.rs:3): the same MIR (R98.6-2)\n";
    assert_eq!(control_units(verbose), Some(3));
}

/// Design 58.11, property 7. The runner reads the comment tokens of the two trees itself. A
/// true output gives no problem. Negative test: a text that is not in the new tree, a text
/// that is not in the old tree, a position that is not the position of the comment, a comment
/// that shows two times, and a count line that does not agree give a problem each.
// rule+ R58.11-1
// rule- R58.11-1
// rule- R60.4-6
#[test]
fn the_ninth_property_finds_a_changed_point_with_no_line() {
    let good = "step 0\n  control flow: 1 body\n    demo::f (src/lib.rs:3): graph changes: +1 branch, +3 arrows, −1 arrow\n        graph changes: +1 branch, +3 arrows, −1 arrow\n          + branch `x > 3` (src/lib.rs:4)\n          + arrow entry (src/lib.rs:3) → branch `x > 3` (src/lib.rs:4)\n          + arrow branch `x > 3` (src/lib.rs:4) → return (src/lib.rs:6) (true)\n          + arrow branch `x > 3` (src/lib.rs:4) → call `demo::g` (src/lib.rs:5) (false)\n          − arrow entry (src/lib.rs:-3) → call `demo::g` (src/lib.rs:-4)\n";
    assert!(flow_problems(good).is_empty(), "{:?}", flow_problems(good));
    // The negative case: a line of an arrow is missing, and the count of the bodies is wrong.
    let bad = good
        .replace("          − arrow entry (src/lib.rs:-3) → call `demo::g` (src/lib.rs:-4)\n", "")
        .replace("1 body", "2 bodies");
    assert_eq!(flow_problems(&bad).len(), 2, "{:?}", flow_problems(&bad));
}

#[test]
fn the_seventh_property_finds_a_false_mark_no_edit() {
    let tree = |text: &str| -> BTreeMap<String, Vec<u8>> { [("src/lib.rs".to_string(), text.as_bytes().to_vec())].into_iter().collect() };
    let old = tree(
        "/// Gives the price.\n#[doc = \"The tax is 10 percent.\"]\npub fn price(x: u32) -> u32 {\n    /* One.\r\n       Two. */\n    x + x / 10 // ten\n}\npub const TEXT: &str = \"// no comment\";\n",
    );
    let new = tree(
        "\n/// Gives the price.\n#[doc = \"The tax is 10 percent.\"]\npub fn price(x: u32) -> u32 {\n    /* One.\n       Two. */\n    x + x / 5 // ten\n}\npub const TEXT: &str = \"// no comment\";\n",
    );
    let fact = "  ◆ f1 derived: changed literal `10` → `5` at `shop::price/tail/rhs/rhs` [semantics]\n";
    let docs = "      docs of `shop::price`, no edit in this step (src/lib.rs:2-3):\n          | /// Gives the price.\n          | #[doc = \"The tax is 10 percent.\"]\n";
    let block = "      comment above line 7, no edit in this step (src/lib.rs:5-6):\n          | /* One.\n          |        Two. */\n";
    let end = "      comment at the end of line 7, no edit in this step (src/lib.rs:7): `// ten`\n";
    let note = format!("      {COMMENT_NOTE}\n");
    let count = |count: usize| format!("  comments: {count} comment(s) of the changed items have no edit in this step\n");
    let good = format!("{fact}{docs}{block}{end}{note}{}", count(3));
    assert_eq!(comment_problems(&good, &old, &new), Vec::<String>::new());
    // The helpers: the note is in no list, and a comment with an edit has no text.
    let subs: Vec<String> = format!("in: shop::price\n{docs}{note}docs of `shop::cost`, changed in this step: see f2\nlines: src/lib.rs:7")
        .lines()
        .map(|line| line.trim().to_string())
        .collect();
    let (other, comments) = comment_subs(&subs);
    assert_eq!(other, ["in: shop::price", "lines: src/lib.rs:7"]);
    assert_eq!(
        comments,
        [
            Comment {
                head: "docs of `shop::price`, no edit in this step (src/lib.rs:2-3)".into(),
                text: Some(vec!["/// Gives the price.".into(), "#[doc = \"The tax is 10 percent.\"]".into()])
            },
            Comment {
                head: "docs of `shop::cost`, changed in this step: see f2".into(),
                text: None
            }
        ]
    );

    let problem = |output: String, words: &str| {
        let problems = comment_problems(&output, &old, &new);
        assert!(
            problems.iter().any(|problem| problem.contains(words)),
            "the output must give a problem with `{words}`:\n{output}\n{problems:#?}"
        );
    };
    // A text that the new tree does not have at the position.
    problem(format!("{fact}{}{}", end.replace("// ten", "// five"), count(1)), "do not give the text");
    // A cut text.
    problem(
        format!(
            "{fact}{}{}",
            docs.replace("          | #[doc = \"The tax is 10 percent.\"]\n", ""),
            count(1)
        ),
        "do not give the text",
    );
    // The position of a different line.
    problem(
        format!("{fact}{}{}", end.replace("src/lib.rs:7)", "src/lib.rs:6)"), count(1)),
        "do not give the text",
    );
    // A text in a string literal is no comment token.
    problem(
        format!(
            "{fact}      comment above line 9, no edit in this step (src/lib.rs:9): `// no comment`\n{}",
            count(1)
        ),
        "do not give the text",
    );
    // A `docs` fact has the line of the comment (an output with positions).
    problem(
        format!(
            "{fact}{end}  ◆ f2 derived: added comment `// ten` [docs]\n      lines: src/lib.rs:7\n{}",
            count(1)
        ),
        "a `docs` fact has a line",
    );
    assert_eq!(
        comment_problems(
            &format!(
                "{fact}{end}  ◆ f2 derived: added comment `// five` [docs]\n      lines: src/lib.rs:8\n{}",
                count(1)
            ),
            &old,
            &new
        ),
        Vec::<String>::new()
    );
    // The comment is in the new tree, and the old tree does not have it.
    let other_old = tree("/// Gives the price.\npub fn price(x: u32) -> u32 {\n    x + x / 10 // 10\n}\n");
    assert!(
        comment_problems(&format!("{fact}{end}{}", count(1)), &other_old, &new)
            .iter()
            .any(|problem| problem.contains("no file of the old tree"))
    );
    // A comment that shows two times.
    problem(format!("{fact}{end}{fact}{end}{}", count(1)), "shows two times");
    // The count line.
    problem(format!("{fact}{docs}{end}{}", count(3)), "the count line(s)");
    problem(format!("{fact}{docs}{end}"), "the count line(s)");
    problem(format!("{fact}{}", count(1)), "the count line(s)");
}
