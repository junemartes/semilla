//! The text of a statement in the review view: its lines in the intent file without its inner
//! statements, with its `//` comments.
//!
//! - The `//` lines directly above a statement are its comments, except the lines that go on
//!   with the end comment of the line above them: a `//` line indented more than the
//!   statement, after a line with an end comment. Those lines belong to the statement above.
//! - Long lines wrap at `WIDTH` characters; no line is cut. Each line starts with no space, but
//!   a line of a Python statement keeps its indent, which is a part of the code.
//! - The text of a statement prints as the file has it, on as many lines as it needs: no
//!   side of a statement is cut.
//! - The contents show the text of a statement on one line, cut at `WIDTH - 20` characters. The
//!   line keeps the spaces inside a string literal: only a run of white space outside a string
//!   becomes one space, and a line break inside a string is `\n`.
//! - The folded head of a statement (see `viewhead.rs`) is its text on one line with each block
//!   of code as `{ … }`: a block after the kind word of the statement or after `=>`. It keeps
//!   each other part: the kind, the scope, the anchor, `except`, and `unlike`.
//! - An anchor (`after { … }`, `before { … }`) of more than `ANCHOR_SHORT` characters shows
//!   one time; a later statement with the same anchor says "after the same anchor as [N]".

use std::collections::BTreeMap;

use semilla_syntax::lang::scan::{Piece, Scan as Pieces};
use semilla_syntax::lang::{Lang, Layout};

use crate::intent::{Entry, Op, ScopeName, Stmt};
use crate::regions::Intent;
use crate::review::{Review, View};

/// The longest line of the text of a statement before it wraps.
const WIDTH: usize = 100;

/// The longest anchor text that each statement shows again.
const ANCHOR_SHORT: usize = 60;

/// A top-level brace group of the text of a statement: the start of the word before it, its
/// own range, and the word.
struct Group<'t> {
    word_at: usize,
    range: (usize, usize),
    word: &'t str,
}

impl Review<'_> {
    /// The line (from 1) of a byte of the intent file.
    fn line_of(&self, byte: usize) -> usize {
        self.text[..byte].matches('\n').count() + 1
    }

    /// The line of an entry in the intent file.
    fn entry_line(entry: &Entry) -> Option<usize> {
        match entry {
            Entry::Bind { line, .. } | Entry::Files { line, .. } | Entry::In { line, .. } | Entry::Error { line, .. } => Some(*line),
            Entry::Stmt(stmt) => Some(stmt.line),
            Entry::Step { .. } => None,
        }
    }

    /// The byte where the own text of a statement ends: before its inner statements.
    fn own_end(&self, stmt: &Stmt) -> usize {
        let first = self.line_of(stmt.span.0);
        let inner_line = stmt.op.inner().iter().filter_map(Review::entry_line).min();
        let mut inner_stmts = Vec::new();
        Entry::stmts(stmt.op.inner(), &mut inner_stmts);
        match (inner_line, inner_stmts.first()) {
            (Some(line), _) if line > first => self.text[..stmt.span.1]
                .match_indices('\n')
                .nth(line - 2)
                .map_or(stmt.span.1, |(at, _)| at),
            (_, Some(inner)) => inner.span.0,
            _ => stmt.span.1,
        }
    }

    /// The count of spaces at the start of a line.
    fn indent(line: &str) -> usize {
        line.len() - line.trim_start().len()
    }

    /// A line of the text of a statement with the indent `own`: with no spaces at its ends, but
    /// a line of Python keeps the indent that it has inside the statement.
    fn code_line(line: &str, lang: Lang, own: usize) -> String {
        let inside = if lang.layout() == Layout::Blocks {
            Review::indent(line).saturating_sub(own)
        } else {
            0
        };
        format!("{}{}", " ".repeat(inside), line.trim())
    }

    /// True if a line has code and a `//` comment at its end.
    fn end_comment(line: &str) -> bool {
        !line.trim_start().starts_with("//") && line.contains("//")
    }

    /// The `//` lines directly above a statement that are its own comments.
    fn above(&self, first: usize) -> Vec<String> {
        let all: Vec<&str> = self.text.lines().collect();
        let own = all.get(first - 1).map_or(0, |line| Review::indent(line));
        let run: Vec<&str> = (1..first)
            .rev()
            .map_while(|line| all.get(line - 1).copied().filter(|text| text.trim().starts_with("//")))
            .collect();
        let before = (first - 1).checked_sub(run.len() + 1).and_then(|at| all.get(at));
        let goes_on = before.is_some_and(|line| Review::end_comment(line));
        run.into_iter()
            .rev()
            .skip_while(|line| goes_on && Review::indent(line) > own)
            .map(|line| line.trim().to_string())
            .collect()
    }

    /// The `//` lines after a statement that go on with its end comment.
    fn below(&self, first: usize, last: usize) -> Vec<String> {
        let all: Vec<&str> = self.text.lines().collect();
        let own = all.get(first - 1).map_or(0, |line| Review::indent(line));
        all.iter()
            .skip(last)
            .take_while(|line| line.trim().starts_with("//") && Review::indent(line) > own)
            .map(|line| line.trim().to_string())
            .collect()
    }

    /// A line cut into lines of at most `WIDTH` characters at spaces.
    pub(crate) fn wrap(line: &str) -> Vec<String> {
        line.split(' ').fold(Vec::new(), |mut lines: Vec<String>, word| {
            match lines.last_mut() {
                Some(last) if last.chars().count() + 1 + word.chars().count() <= WIDTH => {
                    last.push(' ');
                    last.push_str(word);
                }
                _ => lines.push(word.to_string()),
            }
            lines
        })
    }

    /// The text of a scope of an `in` entry.
    pub(crate) fn scope_text(scope: &ScopeName) -> String {
        let own = match scope.kind.as_str() {
            "file" => format!("file \"{}\"", scope.name),
            _ => scope.text(),
        };
        let within: Vec<String> = scope.within.iter().map(Review::scope_text).collect();
        std::iter::once(own).chain(within).collect::<Vec<_>>().join(" in ")
    }
}

/// Where a byte of the text of a statement is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Code,
    /// In a comment, up to its end.
    Comment,
    /// In a string literal; true right after a backslash.
    Str(bool),
}

/// The state of a scan for the top-level brace groups of a text.
struct Scan<'t> {
    text: &'t str,
    depth: usize,
    open: usize,
    mode: Mode,
    groups: Vec<Group<'t>>,
    /// The mode after each byte of the text.
    modes: Vec<Mode>,
    /// The bytes of the last raw string literal: its `"` at the end, and the byte after it.
    raw: (usize, usize),
}

impl<'t> Scan<'t> {
    /// The scan of the text of a statement whose code has the language `lang`: its top-level
    /// brace groups, with the word before each, and the mode of each byte. A comment and a
    /// string literal hold no brace of a group, and a block of code in a language other than
    /// Rust is inside a group, so its own braces do not count.
    fn of(text: &'t str, lang: Lang) -> Scan<'t> {
        let foreign = Scan::foreign(text, lang);
        let mut scan = Scan {
            text,
            depth: 0,
            open: 0,
            mode: Mode::Code,
            groups: Vec::new(),
            modes: Vec::with_capacity(text.len()),
            raw: (0, 0),
        };
        text.bytes().enumerate().for_each(|(at, byte)| {
            match foreign.get(&at) {
                Some(mode) => scan.mode = *mode,
                None => scan.step(at, byte),
            }
            scan.modes.push(scan.mode);
        });
        scan
    }

    /// The mode of each byte of the blocks of code in a language other than Rust.
    fn foreign(text: &str, lang: Lang) -> BTreeMap<usize, Mode> {
        let mut modes = BTreeMap::new();
        for (range, lang) in Intent::foreign(text, lang) {
            let mut pieces = Pieces::new(lang, &text[..range.end], range.start);
            while let Some((start, piece)) = pieces.step() {
                let mode = match piece {
                    Piece::Comment => Mode::Comment,
                    Piece::Literal => Mode::Str(false),
                    Piece::Space | Piece::Word | Piece::Mark | Piece::Punct => Mode::Code,
                };
                modes.extend((start..pieces.at).map(|at| (at, mode)));
            }
            // The `}` after the block is code of the statement, also after a string or a comment.
            modes.entry(range.end - 1).and_modify(|mode| *mode = Mode::Code);
        }
        modes
    }

    /// The top-level brace groups of a text, with the word before each.
    fn groups(text: &'t str, lang: Lang) -> Vec<Group<'t>> {
        Scan::of(text, lang).groups
    }

    /// The text on one line: each run of white space outside a string literal is one space,
    /// and a line break inside a string literal is `\n` (`\r` for a carriage return).
    fn one_line(text: &str, lang: Lang) -> String {
        let scan = Scan::of(text, lang);
        let spaced = text.char_indices().fold(String::new(), |mut out, (at, ch)| {
            let in_string = matches!(scan.modes[at], Mode::Str(_));
            match (ch, in_string) {
                ('\n', true) => out.push_str("\\n"),
                ('\r', true) => out.push_str("\\r"),
                (_, true) => out.push(ch),
                _ if !ch.is_whitespace() => out.push(ch),
                _ if !out.ends_with(' ') => out.push(' '),
                _ => {}
            }
            out
        });
        spaced.trim().to_string()
    }

    /// The folded form of the text of a statement on one line: each top-level block after the
    /// kind word (the first word) or after `=>` is `{ … }`.
    fn folded(text: &str, lang: Lang) -> String {
        let kind = text.split_whitespace().next().unwrap_or("");
        let blocks = Scan::groups(text, lang)
            .into_iter()
            .filter(|group| group.word == kind || group.word == "=>");
        let edits: Vec<(usize, usize)> = blocks.map(|group| group.range).collect();
        let short = edits.into_iter().rev().fold(text.to_string(), |mut text, (start, end)| {
            text.replace_range(start..end, "{ … }");
            text
        });
        Scan::one_line(&Scan::first_lines(&short, lang), lang)
    }

    /// The text with only the first line of each string literal that has more than two lines (the
    /// text of a new comment).
    fn first_lines(text: &str, lang: Lang) -> String {
        let modes = Scan::of(text, lang).modes;
        let next = |at: usize| text.as_bytes().get(at + 1);
        let is_break = |at: &usize| text.as_bytes()[*at] == b'\n' || (modes[*at] == Mode::Str(true) && next(*at) == Some(&b'n'));
        let mut strings: Vec<(usize, usize)> = Vec::new();
        for at in (0..modes.len()).filter(|at| matches!(modes[*at], Mode::Str(_))) {
            match strings.last_mut() {
                Some((_, end)) if *end == at => *end = at + 1,
                _ => strings.push((at, at + 1)),
            }
        }
        strings.into_iter().rev().fold(text.to_string(), |mut short, (start, end)| {
            let breaks: Vec<usize> = (start..end).filter(is_break).collect();
            if let [first, _, ..] = breaks[..] {
                short.replace_range(first..end, " …");
            }
            short
        })
    }

    /// The `"` at the end of the raw string literal (`r#"…"#`) that starts at `at`, and the byte after
    /// the literal.
    fn raw_string(&self, at: usize) -> Option<(usize, usize)> {
        let in_word = self.text[..at].ends_with(|ch: char| ch.is_alphanumeric() || ch == '_');
        let rest = self.text[at..].strip_prefix('r').filter(|_| !in_word)?;
        let marks = rest.len() - rest.trim_start_matches('#').len();
        let open = at + marks + 2;
        let body = rest[marks..].strip_prefix('"')?;
        let close = open + body.find(&format!("\"{}", "#".repeat(marks)))?;
        Some((close, close + marks + 1))
    }

    fn step(&mut self, at: usize, byte: u8) {
        let next = self.text.as_bytes().get(at + 1).copied();
        if self.mode == Mode::Code && byte == b'r' {
            self.raw = self.raw_string(at).unwrap_or(self.raw);
        }
        if at < self.raw.1 {
            self.mode = if at < self.raw.0 { Mode::Str(false) } else { Mode::Code };
            return;
        }
        self.mode = match (self.mode, byte) {
            (Mode::Comment, b'\n') | (Mode::Str(false), b'"') => Mode::Code,
            (Mode::Str(false), b'\\') => Mode::Str(true),
            (Mode::Str(_), _) | (Mode::Code, b'"') => Mode::Str(false),
            (Mode::Comment, _) => Mode::Comment,
            (Mode::Code, b'/') if next == Some(b'/') => Mode::Comment,
            (Mode::Code, b'{') => {
                self.open = if self.depth == 0 { at } else { self.open };
                self.depth += 1;
                Mode::Code
            }
            (Mode::Code, b'}') if self.depth > 0 => {
                self.depth -= 1;
                self.close(at);
                Mode::Code
            }
            (Mode::Code, _) => Mode::Code,
        };
    }

    /// Records the group that ends at `at` when it is at the top level.
    fn close(&mut self, at: usize) {
        if self.depth > 0 {
            return;
        }
        let head = self.text[..self.open].trim_end();
        let word_at = head.rfind(char::is_whitespace).map_or(0, |space| space + 1);
        self.groups.push(Group {
            word_at,
            range: (self.open, at + 1),
            word: &head[word_at..],
        });
    }
}

impl View<'_> {
    /// The text of a statement without its inner statements, with its comments above and its
    /// end comment, and each long anchor one time.
    pub(crate) fn stmt_text(&mut self, stmt: &Stmt) -> Vec<String> {
        let review = self.review;
        let first = review.line_of(stmt.span.0);
        let end = review.own_end(stmt);
        let line_end = review.text[end..].find('\n').map_or(review.text.len(), |at| end + at);
        let rest = review.text[end..line_end].trim();
        let mut inner_stmts = Vec::new();
        Entry::stmts(stmt.op.inner(), &mut inner_stmts);
        let tail = if inner_stmts.is_empty() && rest.starts_with("//") { rest } else { "" };
        let below = if tail.is_empty() {
            Vec::new()
        } else {
            review.below(first, review.line_of(line_end))
        };
        let own = self.short(stmt, &review.text[stmt.span.0..end]);
        let one = Scan::one_line(&own, stmt.lang);
        let one = one.trim_end_matches('{').trim_end();
        let folded = match &stmt.op {
            Op::FileText { path, .. } => format!("file {path:?} changed … => …"),
            _ => Scan::folded(own.trim_end().trim_end_matches('{').trim_end(), stmt.lang),
        };
        self.folds.insert(stmt.id, folded);
        let head = match one.char_indices().nth(WIDTH - 20) {
            Some((at, _)) => format!("{} …", &one[..at]),
            None => one.to_string(),
        };
        self.heads.insert(stmt.id, head);
        let body = format!("{} {tail}", own.trim_end());
        let indent = review.text.lines().nth(first - 1).map_or(0, Review::indent);
        let lines = review
            .above(first)
            .into_iter()
            .chain(body.trim_end().lines().map(|line| Review::code_line(line, stmt.lang, indent)))
            .chain(below);
        lines.flat_map(|line| Review::wrap(&line)).collect()
    }

    /// The own text of a statement with each long anchor one time.
    fn short(&mut self, stmt: &Stmt, text: &str) -> String {
        let groups = Scan::groups(text, stmt.lang);
        let anchors: Vec<((usize, usize), String)> = groups
            .iter()
            .filter(|group| matches!(group.word, "after" | "before"))
            .filter_map(|group| {
                let anchor = text[group.range.0..group.range.1].split_whitespace().collect::<Vec<_>>().join(" ");
                let key = format!("{} {anchor}", group.word);
                if anchor.chars().count() <= ANCHOR_SHORT {
                    return None;
                }
                if let Some(owner) = self.anchors.get(&key) {
                    return Some(((group.word_at, group.range.1), format!("{} the same anchor as [{owner}]", group.word)));
                }
                self.anchors.insert(key, stmt.id);
                None
            })
            .collect();
        let edits: BTreeMap<usize, ((usize, usize), String)> = anchors.into_iter().map(|edit| (edit.0.0, edit)).collect();
        edits.into_values().rev().fold(text.to_string(), |mut text, ((start, end), with)| {
            text.replace_range(start..end, &with);
            text
        })
    }
}
