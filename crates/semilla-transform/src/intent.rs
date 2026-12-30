//! The parse of an intent file into entries.
//!
//! The file is lexed as Rust text, and the code inside `{ }` as its own language (see
//! [`crate::regions`]). That code is kept as raw text; a `…` in it is the
//! run hole `$..`. A parse error is an entry of its own: the parse skips to the next `;` or to
//! the next keyword of an entry at the same level, so each other statement still parses.

use std::collections::BTreeMap;

use semilla_syntax::lang::{Lang, marks};
use semilla_syntax::rs::string_value;

use crate::lex::Class;
use crate::regions::Intent;
use crate::shown::Shown as _;
use crate::source::Source;

#[path = "literal.rs"]
mod literal;
pub(crate) use literal::Literal;

/// The raw text inside a pair of braces of the intent file, and its first line.
#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub(crate) conditions: Box<[crate::conditions::Condition]>,
    /// The code, with the marks of its layout (see [`marks::mark_part`]).
    pub(crate) text: String,
    pub(crate) lang: Lang,
    pub(crate) line: usize,
}

/// The place of an insertion in the old tree.
#[derive(Clone, Debug)]
pub(crate) enum Anchor {
    After(Block),
    Before(Block),
    Start,
    End,
    /// No place is stated (`move { … } to file "P"`): the node takes the place of its code in
    /// the new tree.
    Tree,
}

/// The kind and the name of an item. The name of an impl is its header.
#[derive(Clone, Debug)]
pub(crate) struct ScopeName {
    pub(crate) kind: String,
    pub(crate) name: String,
    /// The scopes that hold the item, outermost first: `fn s in impl { D for K }` gives
    /// `impl { D for K }`. A scope of the kind `file` is a file path: the item is at the top
    /// level of that file.
    pub(crate) within: Vec<ScopeName>,
    /// The word `old` or `new` before the kind of a scope or of a `doc` (see `Pick`).
    pub(crate) pick: crate::renames::Pick,
    /// The language of a name that is code (`let { a, b }`).
    pub(crate) lang: Lang,
}

impl ScopeName {
    /// The kind and the name as a statement writes them: `fn x`, `impl { H }`.
    pub(crate) fn text(&self) -> String {
        if self.kind == "impl" {
            format!("impl {{ {} }}", self.name.trim())
        } else {
            format!("{} {}", self.kind, self.name.trim())
        }
    }

    /// The name for a compare with the names of the items of a tree.
    pub(crate) fn normal(&self) -> String {
        crate::scope::ItemScope::normal_name(&self.kind, &self.name, self.lang)
    }

    /// A name with no scopes.
    pub(crate) fn plain(kind: &str, name: &str) -> ScopeName {
        ScopeName {
            kind: kind.to_string(),
            name: name.to_string(),
            within: Vec::new(),
            pick: crate::renames::Pick::Any,
            lang: Lang::default(),
        }
    }
}

/// What a move takes: the one site of a pattern, or one item by its kind and name.
#[derive(Clone, Debug)]
pub(crate) enum Moved {
    Pattern(Block),
    Item(ScopeName),
}

/// One transformation.
#[derive(Clone, Debug)]
pub(crate) enum Op {
    Replace {
        old: Block,
        new: Block,
        inner: Vec<Entry>,
    },
    Rewrite {
        old: Block,
        new: Block,
        inner: Vec<Entry>,
        except: Vec<ScopeName>,
    },
    ReplaceItem(ScopeName),
    /// `remove { OLD }`; with `keep comment`, the plain comment above the node stays.
    Remove {
        old: Block,
        keep_comment: bool,
    },
    RemoveItem(ScopeName),
    /// `add { NEW } [ANCHOR] { inner }`: with inner statements, a `$x` of NEW is a hole that an
    /// inner `move { OLD } to $x` fills with old code.
    Add {
        new: Block,
        at: Option<Anchor>,
        inner: Vec<Entry>,
    },
    /// A new item by its kind and name, with an optional place in the old tree.
    AddItem(ScopeName, Option<Anchor>),
    /// A move to a place in the same scope, or to a place in a different file.
    Move {
        old: Block,
        to: Anchor,
        file: Option<String>,
        inner: Vec<Entry>,
    },
    /// A move into an item by its kind and name (`to trait B`, `to impl { H } in mod m`):
    /// the path of the target, outermost first. A target that a different statement adds
    /// leaves the moved range open, and the move fills it.
    MoveInto {
        old: Moved,
        into: Vec<ScopeName>,
        inner: Vec<Entry>,
    },
    /// A run of statements that moves into the body of a new item; CALL takes its place.
    Extract {
        old: Block,
        call: Block,
        item: ScopeName,
        /// The place of the new item in the old tree, when the new tree cannot give it.
        at: Option<Anchor>,
        inner: Vec<Entry>,
    },
    /// An expression that moves into a new local variable: `move { EXPR } => { USE } to let
    /// NAME`. USE takes the place of each site, and `let NAME = EXPR;` goes before the
    /// statement that holds the sites, or at the anchor.
    ExtractLet {
        old: Block,
        call: Block,
        name: String,
        mutable: bool,
        at: Option<Anchor>,
        inner: Vec<Entry>,
    },
    /// Old code that goes unchanged into new code around it: `…` in NEW is its place.
    Wrap {
        old: Block,
        new: Block,
        inner: Vec<Entry>,
    },
    /// An old item whose body statements take the place of one site; the item goes away.
    Inline {
        item: ScopeName,
        site: Block,
        inner: Vec<Entry>,
    },
    /// A variable whose value takes the place of its one use: `let a = E; f(a);` becomes
    /// `f(E);`. The `let` goes away, and E moves to the use.
    InlineLet(String),
    /// The doc lines of an item become the doc lines of the new item of that name.
    Doc(ScopeName),
    /// A new item that is a copy of an old item with a new name and the inner edits.
    Copy {
        from: ScopeName,
        to: String,
        /// The scopes of the copy in the new tree, outermost first.
        within: Vec<ScopeName>,
        inner: Vec<Entry>,
    },
    /// A copy of old code with no name (a match arm, a field, a run of statements): `copy {
    /// OLD } to after { ANCHOR } { inner }`. The old code stays; the copy goes to the anchor
    /// (with no place: after OLD), and only the inner statements change it.
    CopyRun {
        old: Block,
        at: Option<Anchor>,
        inner: Vec<Entry>,
    },
    /// A text edit in each plain comment and doc comment of the scope.
    Text {
        from: String,
        to: String,
    },
    /// A file that is not Rust and that changed.
    ChangeFile(String),
    BulkText {
        selector: crate::bulk::Selector,
        edit: Literal,
    },
    /// Disjoint literal edits in the original file.
    FileText {
        path: String,
        edits: Vec<Literal>,
    },
    /// One existing TOML value changes at a dotted key path.
    TomlKey {
        path: String,
        key: String,
        action: crate::datafile::KeyAction,
    },
    /// A file whose mode changes: `file "P" mode`.
    ModeFile(String),
    /// A module file that becomes an inline module: `file "P" => mod NAME { inner }`.
    FileToModule {
        file: String,
        module: String,
        inner: Vec<Entry>,
    },
    /// An inline module that becomes a module file: `mod NAME => file "P" { inner }`.
    ModuleToFile {
        module: String,
        file: String,
        inner: Vec<Entry>,
    },
    /// A file that gets a new path: `file "A" => "B" { inner }`. The inner statements apply in
    /// the file; a file that is not Rust takes `changed` in place of them when its bytes change.
    MoveFile {
        from: String,
        to: String,
        changed: bool,
        inner: Vec<Entry>,
    },
    /// Each file under folder A gets the same path under folder B: `folder "A" => "B"`.
    MoveFolder {
        from: String,
        to: String,
    },
    /// A rename of each name token in the scope; with a kind, only the tokens whose place
    /// can name that kind (`rename mod x => y`).
    Rename {
        kind: Option<String>,
        from: String,
        to: String,
    },
    Comment {
        from: String,
        to: String,
    },
    /// `move comment "PART" to after { … }`: the one plain comment that holds PART goes to the
    /// anchor, with its whole text.
    MoveComment {
        from: String,
        at: Anchor,
        line: usize,
        inner: Vec<Entry>,
    },
    AddFile {
        path: String,
        body: Option<Vec<Entry>>,
    },
    RemoveFile(String),
}

/// A statement: its number, its line in the intent file, and its transformation.
#[derive(Clone, Debug)]
pub(crate) struct Stmt {
    pub(crate) id: usize,
    pub(crate) line: usize,
    pub(crate) word: String,
    pub(crate) op: Op,
    /// The byte range of the statement in the intent file.
    pub(crate) span: (usize, usize),
    /// The language of its code, when the statement names no file.
    pub(crate) lang: Lang,
    /// The confirmations `unlike THING: "reason"` at the end of the statement.
    pub(crate) unlike: Vec<Unlike>,
}

/// The count of the first tokens of a run that the name of the run for a confirmation has.
pub(crate) const RUN_NAME_TOKENS: usize = 6;

/// A confirmation of a writer: the thing that the statement adds or removes is new (or really
/// removed), not a move or a copy of the compared thing, for the reason given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unlike {
    /// The compared thing: `KIND NAME` (`fn h`), `file "PATH"`, or `{ CODE }` with the first
    /// tokens of its code.
    pub(crate) thing: String,
    pub(crate) reason: String,
    pub(crate) line: usize,
}

/// One entry of an intent file.
#[derive(Clone, Debug)]
pub(crate) enum Entry {
    Bind {
        pattern: Block,
        head: String,
        line: usize,
        body: Vec<Entry>,
    },
    /// The statements of `body` apply in each file of `paths`.
    Files {
        paths: Vec<String>,
        line: usize,
        body: Vec<Entry>,
    },
    In {
        scope: ScopeName,
        line: usize,
        body: Vec<Entry>,
    },
    Step {
        /// The sentence of the step.
        text: String,
        line: usize,
        body: Vec<Entry>,
    },
    Stmt(Box<Stmt>),
    Error {
        line: usize,
        message: String,
    },
}

impl Unlike {
    /// The words of a text joined by one space.
    pub(crate) fn flat(text: &str) -> String {
        text.split_whitespace().collect::<Vec<&str>>().join(" ")
    }

    /// True when the confirmation names a compared thing: the name that the warning prints
    /// (see [`Unlike::run_name`], [`Unlike::item_name`], and [`Unlike::file_name`]) or the
    /// label of the thing, or for `{ CODE }` the start of its code up to the first `…` (the
    /// spaces do not count).
    pub(crate) fn names(&self, label: &str, code: &str) -> bool {
        let bare = |text: &str| text.split_whitespace().collect::<String>();
        let start = self.thing.strip_prefix("{ ").and_then(|thing| thing.strip_suffix(" }"));
        let start = start.map(|start| start.split('…').next().unwrap_or_default());
        bare(&self.thing) == bare(label) || start.is_some_and(|start| !start.trim().is_empty() && bare(code).starts_with(&bare(start)))
    }

    /// The name of a run of code for a confirmation: `{ FIRST TOKENS }` with its first
    /// [`RUN_NAME_TOKENS`] tokens. When they cut a bracket, a `…` and the close of each open
    /// bracket follow them, so the parser reads the name back.
    pub(crate) fn run_name(code: &str, lang: Lang) -> String {
        let src = Source::part(code, lang);
        let first: Vec<&str> = src.tokens.toks.iter().take(RUN_NAME_TOKENS).map(|tok| tok.text.as_str()).collect();
        let open = first.iter().fold(Vec::new(), |mut open: Vec<&str>, text| {
            match *text {
                "(" => open.push(")"),
                "[" => open.push("]"),
                "{" => open.push("}"),
                ")" | "]" | "}" => {
                    open.pop();
                }
                _ => {}
            }
            open
        });
        let cut = if open.is_empty() {
            String::new()
        } else {
            format!(" … {}", open.iter().rev().copied().collect::<Vec<&str>>().join(" "))
        };
        format!("{{ {}{cut} }}", first.join(" "))
    }

    /// The name of a whole item for a confirmation from its label (`fn h`): an `impl` writes
    /// its header in a block (`impl { Display for Gauge }`), as a statement names it.
    pub(crate) fn item_name(label: &str) -> String {
        match label.strip_prefix("impl ") {
            Some(header) if !header.trim_start().starts_with('{') => format!("impl {{ {} }}", Unlike::flat(header)),
            _ => Unlike::flat(label),
        }
    }

    /// The name of a whole file for a confirmation: `file "PATH"`.
    pub(crate) fn file_name(path: &str) -> String {
        format!("file {path:?}")
    }
}

impl Entry {
    /// Each statement of a list of entries, also the inner statements, in the order of the file.
    pub(crate) fn stmts<'a>(entries: &'a [Entry], out: &mut Vec<&'a Stmt>) {
        Entry::walk(entries, &mut |entry| {
            if let Entry::Stmt(stmt) = entry {
                out.push(stmt);
            }
        });
    }

    /// The text of each parse error of a list of entries, also inside the bodies and the inner
    /// statements, in the order of the file: `intent line N: MESSAGE`.
    pub(crate) fn errors(entries: &[Entry]) -> Vec<String> {
        let mut out = Vec::new();
        Entry::walk(entries, &mut |entry| {
            if let Entry::Error { line, message } = entry {
                out.push(format!("intent line {line}: {message}"));
            }
        });
        out
    }

    /// Calls `visit` on each entry of a list, then on the entries of its body or of its inner
    /// statements, in the order of the file.
    fn walk<'a>(entries: &'a [Entry], visit: &mut impl FnMut(&'a Entry)) {
        for entry in entries {
            visit(entry);
            match entry {
                Entry::Bind { body, .. } | Entry::Files { body, .. } | Entry::In { body, .. } | Entry::Step { body, .. } => Entry::walk(body, visit),
                Entry::Stmt(stmt) => Entry::walk(stmt.op.inner(), visit),
                Entry::Error { .. } => {}
            }
        }
    }

    /// The scopes around each statement, outermost first, as a statement writes them after
    /// `in` (`in fn x`), by the number of the statement.
    pub(crate) fn scope_texts(entries: &[Entry]) -> BTreeMap<usize, Vec<String>> {
        let mut out = BTreeMap::new();
        Entry::scopes_into(entries, &mut Vec::new(), &mut out);
        out
    }

    fn scopes_into(entries: &[Entry], chain: &mut Vec<String>, out: &mut BTreeMap<usize, Vec<String>>) {
        for entry in entries {
            match entry {
                Entry::In { scope, body, .. } => {
                    chain.push(format!("in {}", scope.text()));
                    Entry::scopes_into(body, chain, out);
                    chain.pop();
                }
                Entry::Bind { body, .. } | Entry::Files { body, .. } | Entry::Step { body, .. } => Entry::scopes_into(body, chain, out),
                Entry::Stmt(stmt) => {
                    out.insert(stmt.id, chain.clone());
                }
                Entry::Error { .. } => {}
            }
        }
    }
}

impl Op {
    /// The inner statements of a statement.
    pub(crate) fn inner(&self) -> &[Entry] {
        match self {
            Op::Replace { inner, .. }
            | Op::Rewrite { inner, .. }
            | Op::Move { inner, .. }
            | Op::MoveInto { inner, .. }
            | Op::Wrap { inner, .. }
            | Op::Copy { inner, .. }
            | Op::CopyRun { inner, .. }
            | Op::Extract { inner, .. }
            | Op::ExtractLet { inner, .. }
            | Op::Inline { inner, .. }
            | Op::MoveFile { inner, .. }
            | Op::FileToModule { inner, .. }
            | Op::ModuleToFile { inner, .. }
            | Op::MoveComment { inner, .. }
            | Op::Add { inner, .. } => inner,
            Op::AddFile { body: Some(body), .. } => body,
            _ => &[],
        }
    }
}

pub(crate) const STARTS: &[&str] = &[
    "files", "bind", "file", "folder", "in", "step", "replace", "rewrite", "remove", "add", "move", "rename", "comment", "copy", "text", "inline",
    "doc", "wrap",
];
/// The kind of the target of `move { OLD } to $x`: a hole of the NEW of the outer `add`.
pub(crate) const HOLE_KIND: &str = "$";
pub(crate) const KINDS: &[&str] = &[
    "fn",
    "struct",
    "enum",
    "union",
    "trait",
    "mod",
    "const",
    "static",
    "type",
    "macro",
    "impl",
    "class",
    "interface",
    "namespace",
    "var",
];
/// The kinds of a member of an item: `add`, `remove`, `rename`, and `doc` name a variant or a field
/// by its kind and name (`add field f`, `remove variant A`, `rename field f => g`, `doc field f`).
pub(crate) const MEMBER_KINDS: &[&str] = &["variant", "field"];
/// The kinds of a scope below an item, only after `in`: a `let` statement by its pattern
/// (`let known`, `let { (a, b) }`), a statement by its first tokens (`stmt { self.check(…) }`),
/// a match arm by its pattern (`arm { Carry::None }`), and a `use` item by the start of its
/// tree (`use a`, `use { a::{B, C} }`).
pub(crate) const LOCAL_KINDS: &[&str] = &["let", "stmt", "arm", "use"];

type Parsed<T> = Result<(T, usize), String>;

/// The parser of an intent file.
pub(crate) struct Parser {
    pub(crate) intent: Intent,
    next_id: usize,
    /// The errors of the confirmations of the statement that the parser reads: they come
    /// after the statement in its list.
    pending: Vec<Entry>,
}

impl Parser {
    /// The entries of an intent file. Its code in no `file` entry has the language `lang`.
    pub(crate) fn parse(text: &str, lang: Lang) -> Vec<Entry> {
        let mut intent = Intent::of(text, lang);
        intent.src.tokens.seal("unlike");
        let len = intent.src.tokens.toks.len();
        let mut parser = Parser {
            intent,
            next_id: 1,
            pending: Vec::new(),
        };
        parser.list(0, len)
    }

    fn list(&mut self, lo: usize, hi: usize) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut i = lo;
        while i < hi {
            i = self.one(i, hi, &mut entries);
        }
        entries
    }

    fn one(&mut self, i: usize, hi: usize, entries: &mut Vec<Entry>) -> usize {
        if self.is(i, ";") {
            return i + 1;
        }
        match self.entry(i) {
            Ok((entry, next)) => {
                entries.push(entry);
                entries.append(&mut self.pending);
                next
            }
            Err(message) => {
                let line = self.line(i);
                let next = self.recover(i, hi);
                let toks = &self.intent.src.tokens;
                let open = (i..next).find(|at| toks.toks[*at].text == "{" && toks.tree_end[*at] == at + 1);
                let (next, message) = match open {
                    Some(at) => (
                        hi,
                        format!(
                            "{message}; the `{{` at line {} has no `}}`, so no statement from there to line {} is checked",
                            self.line(at),
                            self.line(hi.saturating_sub(1))
                        ),
                    ),
                    // Each token of the file is in an entry with an answer or in the range that an
                    // error names.
                    None => (
                        next,
                        format!("{message}; no statement is checked from there to {}", self.resume(next, hi)),
                    ),
                };
                entries.push(Entry::Error { line, message });
                next
            }
        }
    }

    /// The token where the parse goes on after an entry at token `i` that does not parse: the
    /// next `;`, or the next start word of an entry at the same level that is the first word of
    /// its line or comes after a `}`. A start word between the other parts of the entry (`in`,
    /// `file`, `comment` in `move const A in file "P" to file "Q" { … }`) is a part of it, so
    /// its blocks never become entries of their own.
    fn recover(&self, i: usize, hi: usize) -> usize {
        let toks = &self.intent.src.tokens;
        let next = |at: usize| toks.tree_end.get(at).map_or(hi, |end| (*end).max(at + 1));
        let starts = |at: usize| STARTS.contains(&toks.toks[at].text.as_str()) && (self.line(at) != self.line(at - 1) || self.is(at - 1, "}"));
        let after = std::iter::successors(Some(next(i)), |at| Some(next(*at)));
        after.take_while(|at| *at < hi).find(|at| self.is(*at, ";") || starts(*at)).unwrap_or(hi)
    }

    /// The words that name the token where the parse goes on after an error.
    fn resume(&self, next: usize, hi: usize) -> String {
        match self.intent.src.tokens.toks.get(next).filter(|_| next < hi) {
            Some(tok) => format!("the `{}` at line {}", tok.text, self.line(next)),
            None => "the end of its block".to_string(),
        }
    }

    pub(crate) fn line(&self, i: usize) -> usize {
        self.intent.src.tokens.toks.get(i).map_or(0, |tok| self.intent.src.tokens.line(tok.start))
    }

    fn is(&self, i: usize, text: &str) -> bool {
        self.intent.src.tokens.toks.get(i).is_some_and(|tok| tok.text == text)
    }

    fn found(&self, i: usize) -> String {
        self.intent.src.tokens.tok_or_end(i)
    }

    fn word(&self, i: usize, text: &str) -> Result<usize, String> {
        if self.is(i, text) {
            Ok(i + 1)
        } else {
            Err(format!("`{text}` expected, found {}", self.found(i)))
        }
    }

    fn string(&self, i: usize) -> Parsed<String> {
        let tok = self.intent.src.tokens.toks.get(i).map_or("", |tok| tok.text.as_str());
        string_value(tok)
            .map(|value| (value, i + 1))
            .ok_or_else(|| format!("a string \"…\" expected, found {}", self.found(i)))
    }

    /// A path: a string in the canonical form of the paths of the trees.
    fn path(&self, i: usize) -> Parsed<String> {
        self.string(i).map(|(path, next)| (path.line(), next))
    }

    fn name(&self, i: usize) -> Parsed<String> {
        if let Some(name) = self.script_name(i) {
            return Ok(name);
        }
        match self.intent.src.tokens.toks.get(i) {
            Some(tok) if tok.class != Class::Punct => Ok((tok.text.clone(), i + 1)),
            _ => Err(format!("a name expected, found {}", self.found(i))),
        }
    }

    /// The name of an item from token `i`, with the type before it: `f`, `A::f`, `A.f`, or `A::~A`.
    fn item_path(&self, i: usize) -> Parsed<String> {
        let destructor = usize::from(self.is(i, "~"));
        let (name, end) = self.name(i + destructor)?;
        let name = format!("{}{name}", "~".repeat(destructor));
        let sign = match (self.is(end, "."), self.is(end, ":") && self.is(end + 1, ":")) {
            (true, _) => ".",
            (_, true) => "::",
            _ => return Ok((name, end)),
        };
        let (rest, end) = self.item_path(end + sign.len())?;
        Ok((format!("{name}{sign}{rest}"), end))
    }

    /// The path of a `use` scope from token `i`: names joined by `::` (`crate::intent`). In a
    /// language other than Rust, the module of an import: names joined by `.`, or a string.
    fn use_path(&self, i: usize) -> Parsed<String> {
        let toks = &self.intent.src.tokens.toks;
        if let Some(path) = toks.get(i).and_then(|tok| semilla_syntax::rs::string_value(&tok.text)) {
            return Ok((path, i + 1));
        }
        let (mut name, mut end) = self.name(i)?;
        while self.is(end, ".") {
            let (next, after) = self.name(end + 1)?;
            name = format!("{name}.{next}");
            end = after;
        }
        while self.is(end, ":") && self.is(end + 1, ":") {
            let (next, after) = self.name(end + 2)?;
            name = format!("{name}::{next}");
            end = after;
        }
        Ok((name, end))
    }

    pub(crate) fn arrow(&self, i: usize) -> Result<usize, String> {
        self.word(i, "=")
            .and_then(|next| self.word(next, ">"))
            .map_err(|_| format!("`=>` expected, found {}", self.found(i)))
    }

    pub(crate) fn block(&self, i: usize) -> Parsed<Block> {
        let tokens = &self.intent.src.tokens;
        let end = tokens
            .tree_end
            .get(i)
            .copied()
            .filter(|end| self.is(i, "{") && *end > i + 1 && self.is(end - 1, "}"));
        let end = end.ok_or_else(|| self.no_block(i))?;
        let (from, to) = (tokens.toks[i].end, tokens.toks[end - 1].start);
        // A `…` is a run only as a token of its own: inside a literal or a comment it is text. The
        // run starts at the column of its `…`, because the column of a line is code in Python.
        let (text, last) = tokens.toks[i + 1..end - 1]
            .iter()
            .filter(|tok| tok.text == "…")
            .fold((String::new(), from), |(mut text, last), tok| {
                text.push_str(&tokens.text[last..tok.start]);
                text.push_str(if text.ends_with(char::is_whitespace) { "$.. " } else { " $.. " });
                (text, tok.end)
            });
        let text = text + &tokens.text[last..to];
        let lang = self.intent.lang_at(from);
        Ok((
            Block {
                text: marks::mark_part(lang, &text),
                lang,
                line: self.line(i),
                conditions: Box::default(),
            },
            end,
        ))
    }

    /// The error for a missing block. A line comment with a `}` in it takes that `}` away, so
    /// the message names the first such comment after `i`.
    fn no_block(&self, i: usize) -> String {
        let tokens = &self.intent.src.tokens;
        let from = tokens.toks.get(i).map_or(tokens.text.len(), |tok| tok.start);
        let docs = tokens
            .toks
            .iter()
            .filter(|tok| tok.class == Class::Doc)
            .map(|tok| (tok.start, tok.text.as_str()));
        let plain = tokens.comments.iter().map(|comment| (comment.start, comment.text.as_str()));
        let eater = docs
            .chain(plain)
            .filter(|(start, text)| *start >= from && crate::lex::Comment::is_line(text) && text.contains('}'))
            .min_by_key(|(start, _)| *start);
        match eater {
            Some((start, text)) => format!(
                "a block `{{ … }}` expected at {}: the `{}` comment at line {} takes the `}}` after it to its line end; put the `}}` on the next line",
                self.found(i),
                if text.starts_with('#') { "#" } else { "//" },
                tokens.line(start)
            ),
            None => format!("a block `{{ … }}` expected, found {}", self.found(i)),
        }
    }

    pub(crate) fn body(&mut self, i: usize) -> Parsed<Vec<Entry>> {
        let (_, end) = self.block(i)?;
        Ok((self.list(i + 1, end - 1), end))
    }

    fn entry(&mut self, i: usize) -> Parsed<Entry> {
        let word = self.intent.src.tokens.toks[i].text.clone();
        match word.as_str() {
            "bind" => self.binding(i),
            "file" => self.file(i + 1),
            "folder" => self.stmt(i, word),
            "in" if self.is(i + 1, "file") => self.file(i + 2),
            "in" => self.scope(i + 1),
            "mod" if self.arrow(i + 2).is_ok() => self.module_to_file(i),
            "step" => {
                let (text, next) = self.string(i + 1)?;
                let text = text.line();
                let (body, end) = self.body(next)?;
                let line = self.line(i);
                Ok((Entry::Step { text, line, body }, end))
            }
            _ if STARTS.contains(&word.as_str()) => self.stmt(i, word),
            _ => Err(format!("an entry expected ({}), found {}", STARTS.join(", "), self.found(i))),
        }
    }

    fn bulk_text(&self, i: usize) -> Parsed<Op> {
        let (folder, next) = self.path(self.word(i, "under")?)?;
        let (suffix, next) = self.string(self.word(next, "ending")?)?;
        let (edit, end) = self.replacement(self.word(next, "changed")?)?;
        let selector = crate::bulk::Selector::new(folder, suffix)?;
        Ok((Op::BulkText { selector, edit }, end))
    }

    fn file(&mut self, i: usize) -> Parsed<Entry> {
        let line = self.line(i);
        let (paths, next) = self.paths(i)?;
        let action = self
            .intent
            .src
            .tokens
            .toks
            .get(next)
            .and_then(|tok| crate::datafile::KeyAction::parse(&tok.text));
        if action.is_some() || self.is(next, "mode") {
            let changed = self.is(next, "changed");
            if action.is_some() && !changed && !self.is(next + 1, "key") {
                return Err("added or removed expects key and a dotted TOML path".to_string());
            }
            let [path] = paths.as_slice() else {
                return Err(format!("`file \"PATH\" {}` takes one file", if changed { "changed" } else { "mode" }));
            };
            let id = self.next_id;
            self.next_id += 1;
            let (op, word, end) = if let Some(action) = action.filter(|_| self.is(next + 1, "key")) {
                let (key, end) = self.string(next + 2)?;
                (
                    Op::TomlKey {
                        path: path.clone(),
                        key,
                        action,
                    },
                    "file changed".to_string(),
                    end,
                )
            } else if changed && self.is(next + 1, "hunks") {
                return Err("state the exact text to replace, insert or delete".into());
            } else if changed && (self.is(next + 1, "{") || self.string(next + 1).is_ok()) {
                let (edits, end) = self.literals(next + 1)?;
                (Op::FileText { path: path.clone(), edits }, "file changed".to_string(), end)
            } else if changed {
                (Op::ChangeFile(path.clone()), "file changed".to_string(), next + 1)
            } else {
                (Op::ModeFile(path.clone()), "file mode".to_string(), next + 1)
            };
            let span = self.span(i, end);
            return Ok((
                Entry::Stmt(Box::new(Stmt {
                    id,
                    line,
                    word,
                    op,
                    span,
                    lang: self.intent.list_lang(span.0),
                    unlike: Vec::new(),
                })),
                end,
            ));
        }
        if let Ok(after) = self.arrow(next) {
            let [from] = paths.as_slice() else {
                return Err("a move `file \"A\" => \"B\"` takes one file".to_string());
            };
            return self.move_file(i, from.clone(), after);
        }
        let (body, end) = self.body(next)?;
        Ok((Entry::Files { paths, line, body }, end))
    }

    /// The statement `file "A" => "B"` after its `=>`: a block of inner statements, the word
    /// `changed`, or nothing. Its number comes before the numbers of its inner statements.
    fn move_file(&mut self, i: usize, from: String, after: usize) -> Parsed<Entry> {
        let line = self.line(i);
        let id = self.next_id;
        self.next_id += 1;
        if self.is(after, "mod") {
            let parsed = self.name(after + 1).and_then(|(module, next)| {
                let (inner, end) = self.inner(next)?;
                Ok((Op::FileToModule { file: from, module, inner }, end))
            });
            return self.numbered(i, id, parsed);
        }
        let parsed = self.path(after).and_then(|(to, next)| {
            if self.is(next, "changed") {
                return Ok((to, true, Vec::new(), next + 1));
            }
            let (inner, end) = self.inner(next)?;
            Ok((to, false, inner, end))
        });
        if parsed.is_err() {
            self.next_id = id;
        }
        let (to, changed, inner, end) = parsed?;
        let op = Op::MoveFile { from, to, changed, inner };
        let span = self.span(i.saturating_sub(1), end);
        let word = "file move".to_string();
        Ok((
            Entry::Stmt(Box::new(Stmt {
                id,
                line,
                word,
                op,
                span,
                lang: self.intent.list_lang(span.0),
                unlike: Vec::new(),
            })),
            end,
        ))
    }

    /// `mod NAME => file "P" { inner }`.
    fn module_to_file(&mut self, i: usize) -> Parsed<Entry> {
        let id = self.next_id;
        self.next_id += 1;
        let parsed = self.name(i + 1).and_then(|(module, next)| {
            let after = self.word(self.arrow(next)?, "file")?;
            let (file, next) = self.path(after)?;
            let (inner, end) = self.inner(next)?;
            Ok((Op::ModuleToFile { module, file, inner }, end))
        });
        self.numbered(i + 1, id, parsed)
    }

    /// The statement of a parsed op of a module file, with the number `id` (given back on an
    /// error).
    fn numbered(&mut self, i: usize, id: usize, parsed: Parsed<Op>) -> Parsed<Entry> {
        if parsed.is_err() {
            self.next_id = id;
        }
        let (op, end) = parsed?;
        let line = self.line(i);
        let span = self.span(i.saturating_sub(1), end);
        let word = "module file".to_string();
        Ok((
            Entry::Stmt(Box::new(Stmt {
                id,
                line,
                word,
                op,
                span,
                lang: self.intent.list_lang(span.0),
                unlike: Vec::new(),
            })),
            end,
        ))
    }

    /// One or more paths: `"a.rs", "b.rs"`.
    fn paths(&self, i: usize) -> Parsed<Vec<String>> {
        let (first, next) = self.path(i)?;
        if !self.is(next, ",") {
            return Ok((vec![first], next));
        }
        let (mut rest, end) = self.paths(next + 1)?;
        rest.insert(0, first);
        Ok((rest, end))
    }

    /// A kind and a name: `fn get`, `impl { Display for Gauge }`.
    fn target(&self, i: usize) -> Parsed<ScopeName> {
        let pick = match self.intent.src.tokens.toks.get(i).map(|tok| tok.text.as_str()) {
            Some("old")
                if self
                    .intent
                    .src
                    .tokens
                    .toks
                    .get(i + 1)
                    .is_some_and(|tok| KINDS.contains(&tok.text.as_str())) =>
            {
                crate::renames::Pick::Old
            }
            Some("new")
                if self
                    .intent
                    .src
                    .tokens
                    .toks
                    .get(i + 1)
                    .is_some_and(|tok| KINDS.contains(&tok.text.as_str())) =>
            {
                crate::renames::Pick::New
            }
            _ => crate::renames::Pick::Any,
        };
        let i = i + usize::from(pick != crate::renames::Pick::Any);
        let (kind, next) = self.name(i)?;
        if !KINDS.contains(&kind.as_str()) {
            return Err(format!("a kind expected ({}), found {}", KINDS.join(", "), self.found(i)));
        }
        let (name, end) = if kind == "impl" {
            self.block(next).map(|(block, end)| (block.text, end))?
        } else {
            self.item_path(next)?
        };
        Ok((
            ScopeName {
                pick,
                ..ScopeName::plain(&kind, &name)
            },
            end,
        ))
    }

    /// A target with its scopes: `fn s in impl { D for K } in file "src/b.rs"`. A statement
    /// ends at its last part: an `in KIND NAME {` or `in file "P" {` that starts on a later
    /// line than the name is no scope of the target, it starts an `in` entry. On the line of
    /// the name, the `{` opens the inner statements. An `in` with no `{` after it is a scope on
    /// each line.
    fn scoped(&self, i: usize) -> Parsed<ScopeName> {
        let (target, next) = self.target(i)?;
        self.within(target, (i, next))
    }

    /// The target of a `doc`, an `add`, or a `remove`: an item, `variant NAME` or `field NAME` with
    /// scopes, or `file "P"` for the inner docs (`//!`) at the top of a file.
    fn doc_target(&self, i: usize) -> Parsed<ScopeName> {
        match self.intent.src.tokens.toks.get(i).map(|tok| tok.text.as_str()) {
            Some(kind) if MEMBER_KINDS.contains(&kind) => {
                let (name, next) = self.name(i + 1)?;
                self.within(ScopeName::plain(kind, &name), (i, next))
            }
            Some("file") => self.path(i + 1).map(|(path, end)| (ScopeName::plain("file", &path), end)),
            _ => self.scoped(i),
        }
    }

    /// One scope after an `in`: `file "P"`, a local scope, or a target.
    fn outer(&self, i: usize) -> Parsed<ScopeName> {
        if self.is(i, "file") {
            self.path(i + 1).map(|(path, end)| (ScopeName::plain("file", &path), end))
        } else {
            self.local_or_target(i)
        }
    }

    /// A local scope (`let NAME`, `let { PAT }`, `stmt { HEAD }`, `arm { PAT }`) or a target.
    fn local_or_target(&self, i: usize) -> Parsed<ScopeName> {
        let Some(kind) = self
            .intent
            .src
            .tokens
            .toks
            .get(i)
            .map(|tok| tok.text.as_str())
            .filter(|kind| LOCAL_KINDS.contains(kind))
        else {
            return self.target(i);
        };
        let (name, end) = if kind == "use" && !self.is(i + 1, "{") {
            self.use_path(i + 1)?
        } else if kind == "let" && !self.is(i + 1, "{") {
            // `let mut NAME` names the `let` of the binding NAME, as `let NAME` does.
            self.name(i + 1 + usize::from(self.is(i + 1, "mut")))?
        } else {
            let (block, end) = self.block(i + 1)?;
            let name = ScopeName {
                lang: block.lang,
                ..ScopeName::plain(kind, &block.text)
            };
            return Ok((name, end));
        };
        Ok((ScopeName::plain(kind, &name), end))
    }

    /// The scopes after the target that starts at token `i` and ends before token `next`.
    /// A chain of scopes `in A in B … {` that starts on a later line than the name is an `in`
    /// entry, also when it has more than one scope.
    fn within(&self, mut target: ScopeName, (i, mut next): (usize, usize)) -> Parsed<ScopeName> {
        while self.is(next, "in") {
            if self.line(next) != self.line(i) && self.is(self.chain_end(next)?, "{") {
                break;
            }
            let (outer, end) = self.outer(next + 1)?;
            target.within.insert(0, outer);
            next = end;
        }
        Ok((target, next))
    }

    /// The token after the chain of scopes `in A in B …` that starts at token `start`, on the
    /// line of `start`.
    fn chain_end(&self, start: usize) -> Result<usize, String> {
        let mut i = start;
        while self.is(i, "in") && self.line(i) == self.line(start) {
            i = self.outer(i + 1)?.1;
        }
        Ok(i)
    }

    /// An `in` entry: a target with the same chain of scopes as the target of a statement
    /// (`in fn f in impl { T } { … }`), then its block.
    fn scope(&mut self, i: usize) -> Parsed<Entry> {
        let (mut scope, mut next) = self.local_or_target(i)?;
        while self.is(next, "in") {
            let (outer, end) = self.outer(next + 1)?;
            scope.within.insert(0, outer);
            next = end;
        }
        let (body, end) = self.body(next)?;
        let line = self.line(i);
        Ok((Entry::In { scope, line, body }, end))
    }

    fn anchor(&self, i: usize) -> Parsed<Anchor> {
        match self.intent.src.tokens.toks.get(i).map(|tok| tok.text.as_str()) {
            Some("after") => self.block(i + 1).map(|(block, end)| (Anchor::After(block), end)),
            Some("before") => self.block(i + 1).map(|(block, end)| (Anchor::Before(block), end)),
            Some("at") if self.is(i + 1, "start") => Ok((Anchor::Start, i + 2)),
            Some("at") if self.is(i + 1, "end") => Ok((Anchor::End, i + 2)),
            _ => Err(format!(
                "a place expected (`after {{ … }}`, `before {{ … }}`, `at start`, `at end`), found {}",
                self.found(i)
            )),
        }
    }

    /// A statement. Its number comes before the numbers of its inner statements; a statement
    /// with an error gives its number back.
    fn stmt(&mut self, i: usize, word: String) -> Parsed<Entry> {
        let line = self.line(i);
        let id = self.next_id;
        self.next_id += 1;
        let parsed = self.op(i + 1, &word);
        if parsed.is_err() {
            self.next_id = id;
        }
        let (op, end) = parsed?;
        let (unlike, end) = self.unlikes(end).unwrap_or_else(|message| {
            let line = self.line(end);
            let message = format!("{message}; the statement is checked with no confirmation");
            self.pending.push(Entry::Error { line, message });
            (Vec::new(), self.clause_end(end))
        });
        let span = self.span(i, end);
        Ok((
            Entry::Stmt(Box::new(Stmt {
                id,
                line,
                word,
                op,
                span,
                lang: self.intent.list_lang(span.0),
                unlike,
            })),
            end,
        ))
    }

    /// The confirmations `unlike THING: "reason"` from token `i` on: `THING` is `KIND NAME`,
    /// `file "PATH"`, or `{ CODE }`; the reason is a string that is not empty.
    fn unlikes(&self, i: usize) -> Parsed<Vec<Unlike>> {
        if !self.is(i, "unlike") {
            return Ok((Vec::new(), i));
        }
        let (thing, next) = match self.intent.src.tokens.toks.get(i + 1).map(|tok| tok.text.as_str()) {
            Some("file") => self.path(i + 2).map(|(path, next)| (Unlike::file_name(&path), next))?,
            Some("{") => self.code(i + 1).map(|(code, next)| (format!("{{ {} }}", Unlike::flat(&code)), next))?,
            _ => self
                .target(i + 1)
                .map(|(name, next)| (Unlike::item_name(&format!("{} {}", name.kind, Unlike::flat(&name.name))), next))?,
        };
        let (reason, next) = self.string(self.word(next, ":")?)?;
        if reason.trim().is_empty() {
            return Err("the reason of an `unlike` confirmation is empty: say why the thing is new and not a move or a copy".to_string());
        }
        let unlike = Unlike {
            thing,
            reason,
            line: self.line(i),
        };
        let (mut rest, end) = self.unlikes(next)?;
        rest.insert(0, unlike);
        Ok((rest, end))
    }

    /// The code of the block `{ CODE }` of a confirmation at token `i`, as the intent file
    /// writes it: a `…` stays a `…`. An error when its brackets do not pair.
    fn code(&self, i: usize) -> Parsed<String> {
        let (_, end) = self.block(i)?;
        let tokens = &self.intent.src.tokens;
        if !crate::lex::Tokens::balanced(&tokens.toks[i + 1..end - 1]) {
            return Err(
                "the brackets of the code of a confirmation `unlike { … }` do not pair: write the name of the run as the warning prints it"
                    .to_string(),
            );
        }
        Ok((tokens.text[tokens.toks[i].end..tokens.toks[end - 1].start].to_string(), end))
    }

    /// The token after the confirmations of a statement that do not parse, from the `unlike`
    /// at token `i`: the place where the parse of the list of the statement goes on (see
    /// [`Parser::recover`]), and at the latest the `}` that closes that list.
    fn clause_end(&self, i: usize) -> usize {
        let tokens = &self.intent.src.tokens;
        let next = |at: &usize| Some(tokens.tree_end.get(*at).map_or(at + 1, |end| (*end).max(at + 1)));
        let close = std::iter::successors(Some(i), next).find(|at| *at >= tokens.toks.len() || tokens.is_close(*at));
        let hi = close.unwrap_or(tokens.toks.len());
        self.recover(i, hi)
    }

    /// The byte range of the tokens `lo..hi`.
    pub(crate) fn span(&self, lo: usize, hi: usize) -> (usize, usize) {
        self.intent.src.tokens.bytes(lo, hi.min(self.intent.src.tokens.toks.len()))
    }

    fn op(&mut self, i: usize, word: &str) -> Parsed<Op> {
        match word {
            "replace" if !self.is(i, "{") => self.scoped(i).map(|(name, end)| (Op::ReplaceItem(name), end)),
            "replace" | "rewrite" => self.pair(i, word),
            "remove" if self.is(i, "file") => self.path(i + 1).map(|(path, end)| (Op::RemoveFile(path), end)),
            "remove" if self.is(i, "{") => {
                let (old, end) = self.block(i)?;
                let keep_comment = self.is(end, "keep") && self.is(end + 1, "comment");
                Ok((Op::Remove { old, keep_comment }, if keep_comment { end + 2 } else { end }))
            }
            "remove" => self.doc_target(i).map(|(name, end)| (Op::RemoveItem(name), end)),
            "add" if self.is(i, "file") => self.add_file(i + 1),
            "add" if self.is(i, "comment") => {
                let (text, next) = self.string(i + 1)?;
                let (at, end) = self.anchor(next)?;
                let new = Block::plain(format!("{text}\n"), (self.intent.list_lang(self.span(i, next).0), self.line(i)));
                Ok((
                    Op::Add {
                        new,
                        at: Some(at),
                        inner: Vec::new(),
                    },
                    end,
                ))
            }
            "add" if self.is(i, "{") => self.add(i),
            "add" => {
                let (name, next) = self.doc_target(i)?;
                if ["after", "before", "at"].iter().any(|word| self.is(next, word)) {
                    return self.anchor(next).map(|(at, end)| (Op::AddItem(name, Some(at)), end));
                }
                Ok((Op::AddItem(name, None), next))
            }
            "move" => self.move_op(i),
            "wrap" => {
                let (old, next) = self.block(i)?;
                let (new, next) = self.block(self.arrow(next)?)?;
                let (inner, end) = self.inner(next)?;
                Ok((Op::Wrap { old, new, inner }, end))
            }
            "doc" => self.doc_target(i).map(|(name, end)| (Op::Doc(name), end)),
            "inline" if self.is(i, "let") => self.name(i + 1).map(|(name, end)| (Op::InlineLet(name), end)),
            "inline" => {
                let (item, next) = self.scoped(i)?;
                let (site, next) = self.block(self.word(next, "into")?)?;
                let (inner, end) = self.inner(next)?;
                Ok((Op::Inline { item, site, inner }, end))
            }
            "copy" if self.is(i, "{") => {
                let (old, next) = self.block(i)?;
                let (at, next) = if self.is(next, "to") {
                    self.anchor(next + 1).map(|(at, end)| (Some(at), end))?
                } else {
                    (None, next)
                };
                let (inner, end) = self.inner(next)?;
                Ok((Op::CopyRun { old, at, inner }, end))
            }
            "copy" => {
                let (from, next) = self.scoped(i)?;
                let (to, next) = self.name(self.word(next, "to")?)?;
                // The scopes of the target end as the scopes of a statement end: a chain on the
                // line of the statement belongs to the target, and its block is the inner block.
                let (target, next) = self.within(ScopeName::plain(&from.kind, &to), (i, next))?;
                let (inner, end) = self.inner(next)?;
                Ok((
                    Op::Copy {
                        from,
                        to,
                        within: target.within,
                        inner,
                    },
                    end,
                ))
            }
            "text" => {
                let (from, next) = self.string(i)?;
                let (to, end) = self.string(self.arrow(next)?)?;
                Ok((Op::Text { from, to }, end))
            }
            "files" => self.bulk_text(i),
            "folder" => {
                let (from, next) = self.path(i)?;
                let (to, end) = self.path(self.arrow(next)?)?;
                Ok((Op::MoveFolder { from, to }, end))
            }
            "rename" => {
                let text = |k: usize| self.intent.src.tokens.toks.get(k).map_or("", |tok| tok.text.as_str());
                let kinded =
                    (KINDS.contains(&text(i)) || MEMBER_KINDS.contains(&text(i)) || text(i) == "local") && text(i) != "impl" && text(i + 1) != "=";
                let kind = kinded.then(|| text(i).to_string());
                let (from, next) = self.name(i + usize::from(kinded))?;
                let (to, end) = self.name(self.arrow(next)?)?;
                Ok((Op::Rename { kind, from, to }, end))
            }
            _ => {
                let (from, next) = self.string(i)?;
                let (to, end) = self.string(self.arrow(next)?)?;
                Ok((Op::Comment { from, to }, end))
            }
        }
    }

    pub(crate) fn inner(&mut self, i: usize) -> Parsed<Vec<Entry>> {
        if self.is(i, "{") { self.body(i) } else { Ok((Vec::new(), i)) }
    }

    /// `except in KIND NAME, in KIND NAME` (the second `in` may be left out): the scopes
    /// where a rewrite does not apply. A scope is an item or a local scope (`let x`,
    /// `stmt { HEAD }`, `arm { PAT }`), so one statement that holds a macro call can be left out.
    pub(crate) fn except(&self, i: usize) -> Parsed<Vec<ScopeName>> {
        if self.is(i, "except") {
            self.except_more(self.word(i + 1, "in")?)
        } else {
            Ok((Vec::new(), i))
        }
    }

    fn except_more(&self, i: usize) -> Parsed<Vec<ScopeName>> {
        let at = if self.is(i, "in") { i + 1 } else { i };
        let (first, next) = self.local_or_target(at)?;
        let (mut rest, end) = if self.is(next, ",") {
            self.except_more(next + 1)?
        } else {
            (Vec::new(), next)
        };
        rest.insert(0, first);
        Ok((rest, end))
    }

    fn add(&mut self, i: usize) -> Parsed<Op> {
        let (new, next) = self.block(i)?;
        let starts_place = ["after", "before", "at"].iter().any(|word| self.is(next, word));
        let (at, end) = if starts_place {
            self.anchor(next).map(|(at, end)| (Some(at), end))?
        } else {
            (None, next)
        };
        let (inner, end) = self.inner(end)?;
        Ok((Op::Add { new, at, inner }, end))
    }

    fn add_file(&mut self, i: usize) -> Parsed<Op> {
        let (path, next) = self.path(i)?;
        let (body, end) = if self.is(next, "{") {
            self.body(next).map(|(body, end)| (Some(body), end))?
        } else {
            (None, next)
        };
        Ok((Op::AddFile { path, body }, end))
    }

    fn move_op(&mut self, i: usize) -> Parsed<Op> {
        if self.is(i, "comment") {
            let (from, next) = self.string(i + 1)?;
            let (at, end) = self.anchor(self.word(next, "to")?)?;
            let line = self.line(i);
            let (inner, end) = if self.is(end, "{") { self.body(end)? } else { (Vec::new(), end) };
            return Ok((Op::MoveComment { from, at, line, inner }, end));
        }
        if !self.is(i, "{") {
            let (name, next) = self.scoped(i)?;
            return self.move_into(Moved::Item(name), self.word(next, "to")?);
        }
        let (old, next) = self.block(i)?;
        // `move { OLD } to $x`: the target is the hole `$x` of the NEW of the outer `add`.
        if self.is(next, "to") && self.is(next + 1, "$") {
            let (name, after) = self.name(next + 2)?;
            let (inner, end) = self.inner(after)?;
            let hole = ScopeName::plain(HOLE_KIND, &name);
            return Ok((
                Op::MoveInto {
                    old: Moved::Pattern(old),
                    into: vec![hole],
                    inner,
                },
                end,
            ));
        }
        let place_words = ["file", "after", "before", "at"];
        if let Some(to) = self.word(next, "to").ok().filter(|to| !place_words.iter().any(|word| self.is(*to, word))) {
            return self.move_into(Moved::Pattern(old), to);
        }
        if let Ok(next) = self.arrow(next) {
            let (call, next) = self.block(next)?;
            let to = self.word(next, "to")?;
            if self.is(to, "let") {
                return self.move_to_let(old, call, to + 1);
            }
            let (item, next) = self.scoped(to)?;
            let (at, next) = if ["after", "before", "at"].iter().any(|word| self.is(next, word)) {
                self.anchor(next).map(|(at, end)| (Some(at), end))?
            } else {
                (None, next)
            };
            let (inner, end) = self.inner(next)?;
            return Ok((Op::Extract { old, call, item, at, inner }, end));
        }
        let next = self.word(next, "to")?;
        let (file, next) = if self.is(next, "file") {
            self.path(next + 1).map(|(path, end)| (Some(path), end))?
        } else {
            (None, next)
        };
        let stated = ["after", "before", "at"].iter().any(|word| self.is(next, word));
        let (to, next) = if file.is_some() && !stated {
            (Anchor::Tree, next)
        } else {
            self.anchor(next)?
        };
        let (inner, end) = self.inner(next)?;
        Ok((Op::Move { old, to, file, inner }, end))
    }

    /// The rest of `move { EXPR } => { USE } to let [mut] NAME [ANCHOR] { inner }` after `let`.
    fn move_to_let(&mut self, old: Block, call: Block, i: usize) -> Parsed<Op> {
        let mutable = self.is(i, "mut");
        let (name, next) = self.name(i + usize::from(mutable))?;
        let (at, next) = if ["after", "before"].iter().any(|word| self.is(next, word)) {
            self.anchor(next).map(|(at, end)| (Some(at), end))?
        } else {
            (None, next)
        };
        let (inner, end) = self.inner(next)?;
        Ok((
            Op::ExtractLet {
                old,
                call,
                name,
                mutable,
                at,
                inner,
            },
            end,
        ))
    }

    /// The rest of `move … to KIND NAME [in KIND NAME]… { inner }`.
    fn move_into(&mut self, old: Moved, i: usize) -> Parsed<Op> {
        if self.is(i, "file") {
            return Err(
                "a move of an item by its kind and name goes into an item (`to fn x in impl { T }`); a move to the top level of a file is `move { HEAD … } to file \"P\" { inner }`"
                    .to_string(),
            );
        }
        let (target, next) = self.scoped(i)?;
        if ["after", "before", "at"].iter().any(|word| self.is(next, word)) {
            return Err(format!(
                "a move into an item takes its place inside the item from the new tree, so it takes no {}; leave it out, or name the place with `move {{ OLD }} to after {{ ANCHOR }}` (an extract `move {{ RUN }} => {{ CALL }} to fn x after {{ … }}` takes one)",
                self.found(next)
            ));
        }
        let mut into = target.within.clone();
        into.push(ScopeName {
            within: Vec::new(),
            ..target
        });
        let (inner, end) = self.inner(next)?;
        Ok((Op::MoveInto { old, into, inner }, end))
    }
}
