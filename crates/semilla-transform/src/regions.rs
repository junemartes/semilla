//! The code of an intent file by its language.
//!
//! The words of an intent file have the tokens of Rust, and the code in its blocks has the
//! language of the file that the statement changes: the path of the entry around it (`file
//! "a.py" { … }`) or of the statement (`to file "a.py" after { … }`) gives it. Code in no such
//! entry has the language of the check (see [`Files::main_lang`]). A block of a language other
//! than Rust is lexed as that language: a quote or a `#` in it has a different meaning there.

use std::collections::BTreeMap;
use std::ops::Range;

use semilla_syntax::lang::Lang;
use semilla_syntax::lang::scan::{Piece, Scan};
use semilla_syntax::rs::string_value;

use crate::eval::Outcome as StmtOutcome;
use crate::files::{Files, Outcome};
use crate::intent::{Entry, KINDS, MEMBER_KINDS, Parser, STARTS, Stmt};
use crate::lex::Class;
use crate::source::Source;

/// The language whose tokens the words of an intent file have.
const HOST: Lang = Lang::Rust;

/// The words before a `{` that opens code. Each other `{` opens a list of entries.
const CODE_WORDS: &[&str] = &[
    "replace", "rewrite", "move", "remove", "add", "wrap", "copy", "after", "before", "into", "unlike", "impl", "let", "stmt", "arm", "use", "bind",
    "in", "inline",
];

/// The byte range and the language of each block of code that is no Rust code.
pub(crate) type Regions = Vec<(Range<usize>, Lang)>;

/// The source of an intent file, with the byte range and the language of each block that is no
/// Rust code.
#[derive(Clone, Debug)]
pub(crate) struct Intent {
    pub(crate) src: Source,
    pub(crate) regions: Regions,
    /// The byte where each list of entries starts or goes on, and the language of its code.
    lists: Vec<(usize, Lang)>,
}

/// The walk over the words of an intent file.
struct Walk<'a> {
    text: &'a str,
    scan: Scan<'a>,
    /// The language of each open list of entries.
    open: Vec<Lang>,
    /// The language of the last path of the open statement.
    path: Option<Lang>,
    /// True after the word `file`, up to a word that is no part of its paths.
    paths: bool,
    /// The last three tokens, the last one first.
    last: [&'a str; 3],
    regions: Regions,
    lists: Vec<(usize, Lang)>,
}

impl Files {
    /// The language of the code of an intent file in no `file` entry, for a check of these files
    /// against `new`: Rust when a Rust file changes, else the language with the most changed
    /// files. TypeScript counts with JavaScript, as its patterns fit both.
    pub(crate) fn main_lang(&self, new: &Files) -> Lang {
        let paths = self.texts.keys().chain(new.texts.keys().filter(|path| !self.texts.contains_key(*path)));
        let changed = paths.filter(|path| self.texts.get(*path) != new.texts.get(*path));
        let counts = changed.filter_map(|path| Lang::of_path(path)).fold(BTreeMap::new(), |mut counts, lang| {
            *counts.entry(lang).or_insert(0_usize) += 1;
            counts
        });
        // Rust first: its statements can name no other language. Then the family with the most files,
        // and in it the first language, whose grammar reads the code of the others too.
        let size = |lang: Lang| counts.iter().filter(|(of, _)| of.is_family(lang)).map(|(_, count)| count).sum::<usize>();
        let langs = || Lang::ALL.iter().copied().filter(|lang| counts.contains_key(lang));
        let rust = langs().find(|lang| !lang.is_lowered());
        rust.or_else(|| langs().rev().max_by_key(|lang| size(*lang))).unwrap_or_default()
    }
}

impl Intent {
    /// The source of an intent file whose code has the language `lang` where no path gives one.
    pub(crate) fn of(text: &str, lang: Lang) -> Intent {
        let (regions, lists) = Walk::regions(text, lang);
        if regions.is_empty() {
            return Intent {
                src: Source::parse(text, HOST),
                regions,
                lists,
            };
        }
        // Each region has a placeholder of its length, so the lexer of Rust reads the words of
        // the file around it.
        let mut masked = text.to_string();
        for (range, _) in &regions {
            let blank = |c: char| if c.is_whitespace() { c.to_string() } else { "_".repeat(c.len_utf8()) };
            let mask: String = text[range.clone()].chars().map(blank).collect();
            masked.replace_range(range.clone(), &mask);
        }
        let mut src = Source::parse(&masked, HOST);
        src.tokens.graft(text, &regions);
        Intent { src, regions, lists }
    }

    /// The byte range and the language of each block of a text that is no Rust code, when `lang`
    /// is the language where no path gives one.
    pub(crate) fn foreign(text: &str, lang: Lang) -> Regions {
        Walk::regions(text, lang).0
    }

    /// The language of the code at a byte.
    pub(crate) fn lang_at(&self, at: usize) -> Lang {
        let region = self.regions.iter().find(|(range, _)| range.start <= at && at <= range.end);
        region.map_or(HOST, |(_, lang)| *lang)
    }

    /// The language of the code of a statement that starts at a byte and names no file.
    pub(crate) fn list_lang(&self, at: usize) -> Lang {
        let next = self.lists.partition_point(|(start, _)| *start <= at);
        next.checked_sub(1).map_or(HOST, |last| self.lists[last].1)
    }

    /// The language of the first `file "P"` of an intent file whose path has one: the language
    /// of its code when there are no trees.
    pub(crate) fn lang_of_paths(text: &str) -> Lang {
        let mut scan = Scan::new(HOST, text, 0);
        let pieces = std::iter::from_fn(|| scan.step().map(|(start, piece)| (piece, &text[start..scan.at])));
        let words: Vec<&str> = pieces
            .filter(|(piece, _)| !matches!(piece, Piece::Space | Piece::Comment))
            .map(|(_, word)| word)
            .collect();
        let mut paths = words.windows(2).filter(|pair| pair[0] == "file").map(|pair| pair[1].trim_matches('"'));
        paths.find_map(Lang::of_path).unwrap_or_default()
    }
}

impl<'a> Walk<'a> {
    /// The regions and the lists of an intent file.
    fn regions(text: &'a str, lang: Lang) -> (Regions, Vec<(usize, Lang)>) {
        let mut walk = Walk {
            text,
            scan: Scan::new(HOST, text, 0),
            open: vec![lang],
            path: None,
            paths: false,
            last: [""; 3],
            regions: Vec::new(),
            lists: vec![(0, lang)],
        };
        while let Some((start, piece)) = walk.scan.step() {
            if !matches!(piece, Piece::Space | Piece::Comment) {
                walk.token(start, piece);
            }
        }
        (walk.regions, walk.lists)
    }

    fn token(&mut self, start: usize, piece: Piece) {
        let token = &self.text[start..self.scan.at];
        match (piece, token) {
            (Piece::Literal, _) => self.string(token),
            (_, "{") if self.opens_code() => return self.code(),
            (_, "{") => {
                let lang = self.path.take().unwrap_or_else(|| self.lang());
                self.open.push(lang);
                self.lists.push((start, lang));
            }
            (_, "}") if self.open.len() > 1 => {
                self.open.pop();
                self.path = None;
                self.lists.push((start, self.lang()));
            }
            (_, ";") => self.path = None,
            (Piece::Word, "file") => self.paths = true,
            (Piece::Word, _) => {
                self.paths = false;
                // A word that starts a statement ends the statement before it. `in` is a part of
                // a statement too: the path after it is the last one.
                if STARTS.contains(&token) && !self.named() {
                    self.path = None;
                }
            }
            _ => {}
        }
        self.last = [token, self.last[0], self.last[1]];
    }

    fn lang(&self) -> Lang {
        self.path.or(self.open.last().copied()).unwrap_or_default()
    }

    fn string(&mut self, token: &str) {
        if self.paths {
            let path = string_value(token);
            self.path = path.and_then(|path| Lang::of_path(&path)).or(self.path);
        }
    }

    /// True when the last token is the kind of an item, so the token after it is its name.
    fn named(&self) -> bool {
        let kind = self.last[0];
        kind != "impl" && (KINDS.contains(&kind) || MEMBER_KINDS.contains(&kind))
    }

    /// True for a `{` that opens code: it comes after a word of a statement that is no name of
    /// an item (`in fn copy {`), or after `=>`, `==`, or `!=`.
    fn opens_code(&self) -> bool {
        let [last, before, _] = self.last;
        let name = KINDS.contains(&before) && before != "impl" || MEMBER_KINDS.contains(&before);
        let sign = matches!((before, last), ("=", ">" | "=") | ("!", "="));
        sign || (CODE_WORDS.contains(&last) && !name)
    }

    /// Reads the code after a `{` up to its `}`.
    fn code(&mut self) {
        let lang = self.lang();
        let start = self.scan.at;
        let end = if self.last[0] == "unlike" {
            // The code of a confirmation can cut its brackets: a `:` and a string end it.
            let close = self.text[start..].match_indices('}').map(|(at, _)| start + at);
            let clause = |at: &usize| {
                self.text[at + 1..]
                    .trim_start()
                    .strip_prefix(':')
                    .is_some_and(|rest| rest.trim_start().starts_with('"'))
            };
            let mut close = close;
            close.find(clause).map_or(self.text.len(), |at| at + 1)
        } else {
            Scan::new(lang, self.text, start).group(start)
        };
        let close = if self.text[start..end].ends_with('}') { end - 1 } else { end };
        if lang.is_lowered() && start < close {
            self.regions.push((start..close, lang));
        }
        self.scan = Scan::new(HOST, self.text, end);
        // The `}` is the last token now: the `{` after it opens the inner statements.
        self.last = ["}", "", ""];
    }
}

impl Entry {
    /// The statements of an entry that no `file` entry holds, with no inner statements. They read
    /// the files of one language: the language of their code.
    pub(crate) fn in_no_file(&self) -> Vec<&Stmt> {
        match self {
            Entry::Stmt(stmt) => vec![stmt],
            Entry::Bind { body, .. } | Entry::In { body, .. } | Entry::Step { body, .. } => body.iter().flat_map(Entry::in_no_file).collect(),
            Entry::Files { .. } | Entry::Error { .. } => Vec::new(),
        }
    }
}

impl Parser {
    /// A name of JavaScript with a `$` or a `#` in it (`$item`, `#count`), or in brackets
    /// (`[Symbol.iterator]`), which is more than one token of the intent file.
    pub(crate) fn script_name(&self, i: usize) -> Option<(String, usize)> {
        let toks = &self.intent.src.tokens.toks;
        let first = toks.get(i).filter(|tok| self.intent.list_lang(tok.start).words().dollar)?;
        if first.text == "[" {
            let end = self.intent.src.tokens.tree_end[i];
            return Some((self.intent.src.tokens.text[first.start..toks[end - 1].end].to_string(), end));
        }
        let part = |tok: &crate::lex::Tok| tok.class != Class::Punct || tok.text == "$";
        let glued = |k: usize| toks[k].start == toks[k - 1].end && part(&toks[k]);
        let end = (i + 1..toks.len()).find(|k| !glued(*k)).unwrap_or(toks.len());
        let name: String = toks[i..end].iter().map(|tok| tok.text.as_str()).collect();
        let starts = part(first) || first.text == "#";
        (starts && end > i + 1 && name.len() > 1).then_some((name, end))
    }
}

impl Outcome {
    /// A false statement in no `file` entry has a note on each changed file that it does not
    /// read: a file of a different language.
    pub(crate) fn lang_hints(&mut self, entries: &[Entry], (old, new): (&Files, &Files)) {
        let changed = new.texts.iter().filter(|(path, text)| old.texts.get(*path) != Some(*text));
        let changed: Vec<(&String, Lang)> = changed.filter_map(|(path, _)| Some((path, new.lang_of(path)?))).collect();
        for stmt in entries.iter().flat_map(Entry::in_no_file) {
            let Some((path, lang)) = changed.iter().find(|(_, lang)| !lang.is_family(stmt.lang)) else {
                continue;
            };
            let result = self.stmts.iter_mut().find(|result| result.id == stmt.id);
            let failed = result.filter(|result| matches!(result.outcome, StmtOutcome::Fail(_)));
            if let Some(result) = failed {
                result.notes.push(format!(
                    "a statement in no `file` entry reads only the {} files here: for a {} file, write `file \"{path}\" {{ … }}` around it",
                    stmt.lang.name(),
                    lang.name()
                ));
            }
        }
    }
}
