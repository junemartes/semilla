//! The exact rule, as a measure: does the text of each statement state the change exactly?
//! See "The exact rule" in `README.md`.
//!
//! - A token of the new tree that a statement makes (its origin is the statement) is WRITTEN
//!   when one longest common run of the made tokens and of the tokens of the new side of the
//!   statement outside its holes (repeated once for each site) pairs it. A made token that no
//!   such run pairs comes from the new tree through a hole (`…`, a name form, `doc`).
//! - A token of the old tree that a statement removes is written when one longest common run of
//!   the removed tokens and of the tokens of the old side outside its holes pairs it.
//! - One longest common run of the made tokens and of the removed tokens of a statement pairs
//!   the tokens that STAY. A pair with a written side is PASTED: the text writes code that stays.
//! - A made token that is not written and does not stay is a HIDDEN new token; a removed token
//!   that is not written and does not stay is a HIDDEN removed token. A `,` is never hidden:
//!   the `,` after a list element follows the element.
//! - Variant N: a statement that names a whole new or removed item or file has no hidden token.
//!   Variant L: its tokens count as hidden tokens too.

use std::collections::{BTreeMap, BTreeSet};

use crate::intent::{Block, Entry, Op, Parser, Stmt};
use crate::pairs::Pairs;
use crate::pattern::{Elem, Holes, Pattern};
use crate::source::Source;
use crate::textdiff::TextDiff;
use crate::trace::Prov;

/// A token of one side: its file and its token index.
pub(crate) type At = (String, usize);

/// A changed line: true for the old side, the file, and the line from 1.
pub(crate) type Line = (bool, String, usize);

/// The kind of a statement whose new tokens are hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HiddenKind {
    /// (a) New code in a hole of the new side of a `replace` or a `rewrite`, or the new body
    /// of a `replace fn`.
    EditNewSide,
    /// (b) New code in a hole of an `add { … }`.
    AddRun,
    /// (c) A change inside the hole of a `move`, a `rename`, an extract, or a `wrap`.
    Carried,
    /// New doc or comment text that the statement takes from the new tree.
    Doc,
    /// A whole new item or file by its name (hidden only in variant L).
    WholeItem,
    /// Each other statement.
    Other,
}

/// The measure of one statement.
#[derive(Clone, Debug)]
pub struct ExactStmt {
    /// The number of the statement.
    pub id: usize,
    /// The line of the statement in the intent file.
    pub line: usize,
    /// The kind of the statement: its word and its form (`replace {}`, `add fn`).
    pub kind: String,
    /// True when the statement names a whole new or removed item or file.
    pub whole: bool,
    /// The count of the sites of the statement (its edits in the old tree, at least one).
    pub sites: usize,
    /// The lines (file and line) of the hidden new tokens.
    pub hidden_new: Vec<(String, usize)>,
    /// The lines (file and line) of the hidden removed tokens.
    pub hidden_removed: Vec<(String, usize)>,
    /// The count of the pasted tokens.
    pub pasted: usize,
    /// The sites of the old pattern that the diff does not touch: in a file that the statement
    /// changes, and in a different file.
    pub outside: (usize, usize),
    /// True when the statement has inner statements.
    pub inner: bool,
    /// The kind of its hidden new tokens.
    pub hidden_kind: HiddenKind,
    /// The byte range of the statement in the intent file.
    pub span: (usize, usize),
    /// The exact form of a statement with a hidden token (variant N), when the tool can write it.
    pub form: Option<String>,
    /// The tokens that stay under the holes: the pairs of the run of the tokens that stay
    /// with no written side. A word (a name, a keyword, a literal) is in `kept`, each other
    /// token (a mark) in `kept_marks`.
    pub kept: usize,
    pub kept_marks: usize,
    /// The lines of the words that stay under the holes, on the two sides.
    pub kept_lines: Vec<Line>,
    /// The hidden new tokens and the hidden removed tokens inside the code that stays under
    /// the holes: between its first and its last token in one file, on the same side.
    pub inside: (usize, usize),
    /// The class of the hidden tokens of the statement.
    pub class: crate::exactclass::ExactClass,
}

/// The measure of a file whose result equals the new tree.
#[derive(Clone, Debug)]
pub struct Exact {
    pub stmts: Vec<ExactStmt>,
    /// The changed lines of the Rust files: old side, new side.
    pub changed: (usize, usize),
    /// The changed lines with a hidden token, by variant: N, then L.
    pub hidden_lines: (usize, usize),
    /// The changed lines with a hidden token or a word that stays under a hole of a `mixed`
    /// statement.
    pub mixed_lines: usize,
    /// The statements that the rule of the mixed holes refuses.
    pub holes: Vec<crate::holes::Mixed>,
    /// The counts of the full map.
    pub map: crate::MapCount,
    /// The kept elements in the middle of the sites of each statement: kind and new line.
    pub middle: Vec<(usize, Vec<(String, usize)>)>,
}

/// The text of a statement on its two sides, outside the holes.
struct Written {
    old: Vec<String>,
    new: Vec<String>,
    /// True when each token that the statement makes or removes is written: the names of a
    /// `rename`, the texts of a text edit.
    all: bool,
}

/// The inputs of the measure.
pub(crate) struct Census<'a> {
    pub(crate) pairs: &'a Pairs,
    pub(crate) trees: (&'a crate::Files, &'a crate::Files),
    pub(crate) text: &'a str,
}

impl Census<'_> {
    pub(crate) fn run(&self) -> Exact {
        let entries = Parser::parse(self.text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let made = self.made();
        let removed = self.removed();
        let mut sites = self.edit_counts();
        let outside = crate::exactsites::Outside { census: self }.counts(&stmts);
        let measured: Vec<ExactStmt> = stmts
            .iter()
            .map(|stmt| {
                // A statement with no edit in the old tree (an `add`) has one site.
                let sites = sites.remove(&stmt.id).unwrap_or(1);
                let mut one = self.measure(stmt, (made.get(&stmt.id), removed.get(&stmt.id)), sites);
                one.outside = outside.get(&stmt.id).copied().unwrap_or_default();
                one
            })
            .collect();
        let (changed, lines) = self.changed_lines();
        let hidden = |variant_l: bool| {
            let all = measured.iter().filter(|stmt| variant_l || !stmt.whole);
            all.flat_map(ExactStmt::hidden_at)
                .filter(|line| lines.contains(line))
                .collect::<BTreeSet<_>>()
                .len()
        };
        let hidden_lines = (hidden(false), hidden(true));
        let mixed = measured.iter().filter(|stmt| stmt.class == crate::exactclass::ExactClass::Mixed);
        let mixed_lines = mixed
            .flat_map(ExactStmt::all_lines)
            .filter(|line| lines.contains(line))
            .collect::<BTreeSet<_>>()
            .len();
        let locals = self.locals();
        let map = self.map_count(&locals);
        let middle = locals
            .iter()
            .filter(|local| !local.elements.is_empty())
            .map(|local| (local.stmt, local.elements.clone()))
            .collect();
        let holes = locals
            .into_iter()
            .filter(|local| !local.mixed.is_empty())
            .map(|local| crate::holes::Mixed {
                stmt: local.stmt,
                holes: local.mixed,
            })
            .collect();
        Exact {
            stmts: measured,
            changed,
            hidden_lines,
            mixed_lines,
            holes,
            map,
            middle,
        }
    }

    /// The tokens of the new tree that each statement makes, in the order of the files.
    pub(crate) fn made(&self) -> BTreeMap<usize, Vec<At>> {
        let all = self.pairs.map.toks.iter().flat_map(|(file, (toks, _))| {
            toks.iter().enumerate().filter_map(move |(i, prov)| match prov {
                Prov::Made(stmt) if *stmt != 0 => Some((*stmt, (file.clone(), i))),
                _ => None,
            })
        });
        all.fold(BTreeMap::new(), |mut map: BTreeMap<usize, Vec<At>>, (stmt, at)| {
            map.entry(stmt).or_default().push(at);
            map
        })
    }

    /// The tokens of the old tree that each statement removes, in the order of the files.
    pub(crate) fn removed(&self) -> BTreeMap<usize, Vec<At>> {
        let all = self.pairs.map.deleters.iter().flat_map(|(file, (toks, _))| {
            let kept = self.pairs.map.images.get(file);
            toks.iter().enumerate().filter_map(move |(i, deleter)| {
                let gone = kept.is_none_or(|(images, _)| images[i].is_none());
                deleter.filter(|stmt| *stmt != 0 && gone).map(|stmt| (stmt, (file.clone(), i)))
            })
        });
        all.fold(BTreeMap::new(), |mut map: BTreeMap<usize, Vec<At>>, (stmt, at)| {
            map.entry(stmt).or_default().push(at);
            map
        })
    }

    /// The count of the edits of each statement in the old tree.
    pub(crate) fn edit_counts(&self) -> BTreeMap<usize, usize> {
        let all = self.pairs.map.edits.values().flatten();
        all.fold(BTreeMap::new(), |mut map, edit| {
            *map.entry(edit.2).or_insert(0) += 1;
            map
        })
    }

    pub(crate) fn source(&self, old: bool, file: &str) -> Option<&Source> {
        if old {
            self.pairs.map.old.get(file)
        } else {
            self.pairs.map.new.get(file)
        }
    }

    pub(crate) fn text_of(&self, old: bool, (file, i): &At) -> &str {
        self.source(old, file).map_or("", |src| src.tokens.toks[*i].text.as_str())
    }

    pub(crate) fn line_of(&self, old: bool, (file, i): &At) -> (String, usize) {
        let line = self.source(old, file).map_or(0, |src| src.tokens.line(src.tokens.toks[*i].start));
        (file.clone(), line)
    }

    /// The measure of one statement from its made and removed tokens.
    fn measure(&self, stmt: &Stmt, (made, removed): (Option<&Vec<At>>, Option<&Vec<At>>), sites: usize) -> ExactStmt {
        let (made, removed) = (made.map_or(&[][..], Vec::as_slice), removed.map_or(&[][..], Vec::as_slice));
        let written = Written::of(&stmt.op);
        let new_texts: Vec<&str> = made.iter().map(|at| self.text_of(false, at)).collect();
        let old_texts: Vec<&str> = removed.iter().map(|at| self.text_of(true, at)).collect();
        let (new_written, old_written) = Census::written((&new_texts, &old_texts), &written, sites);
        let stay = Align::pairs(&new_texts, &old_texts);
        let pasted = stay.iter().filter(|(n, o)| new_written.contains(n) || old_written.contains(o)).count();
        let (stay_new, stay_old): (BTreeSet<usize>, BTreeSet<usize>) = stay.iter().copied().unzip();
        let hidden = |all: &[At], written: &BTreeSet<usize>, stay: &BTreeSet<usize>, old: bool| -> Vec<At> {
            // The `,` after a list element follows the element: it is never hidden.
            let index = (0..all.len()).filter(|k| !written.contains(k) && !stay.contains(k) && self.text_of(old, &all[*k]) != ",");
            index.map(|k| all[k].clone()).collect()
        };
        let whole = Written::whole(&stmt.op);
        let hidden_at = (
            hidden(made, &new_written, &stay_new, false),
            hidden(removed, &old_written, &stay_old, true),
        );
        let kept = crate::exactclass::Under {
            census: self,
            id: stmt.id,
            sides: (made, removed),
            stay: &stay,
            written: &new_written,
            text: (!written.all).then(|| Written::repeat(&written.new, sites)),
            hidden: (&hidden_at.0, &hidden_at.1),
        }
        .kept();
        let lines = |all: &[At], old: bool| -> Vec<(String, usize)> { all.iter().map(|at| self.line_of(old, at)).collect() };
        let (hidden_new, hidden_removed) = (lines(&hidden_at.0, false), lines(&hidden_at.1, true));
        let open = !whole && (!hidden_new.is_empty() || !hidden_removed.is_empty());
        ExactStmt {
            id: stmt.id,
            line: stmt.line,
            kind: Written::kind(&stmt.op).to_string(),
            whole,
            sites,
            hidden_kind: if whole { HiddenKind::WholeItem } else { HiddenKind::of(&stmt.op) },
            hidden_new,
            hidden_removed,
            pasted,
            outside: (0, 0),
            inner: !stmt.op.inner().is_empty(),
            span: stmt.span,
            form: open.then(|| self.form(stmt, made)).flatten(),
            kept: kept.words,
            kept_marks: kept.marks,
            kept_lines: kept.lines,
            inside: kept.inside,
            class: crate::exactclass::ExactClass::Exact,
        }
        .classed()
    }

    /// The indexes of the made tokens and of the removed tokens that the two sides of a
    /// statement write outside their holes (once for each site).
    fn written((new_texts, old_texts): (&[&str], &[&str]), written: &Written, sites: usize) -> (BTreeSet<usize>, BTreeSet<usize>) {
        let side = |texts: &[&str], tokens: &[String]| {
            if written.all {
                (0..texts.len()).collect()
            } else {
                Align::paired(texts, &Written::repeat(tokens, sites))
            }
        };
        (side(new_texts, &written.new), side(old_texts, &written.old))
    }

    /// The code that a statement writes outside its holes: for its made tokens and for its
    /// removed tokens, true when the text writes the token. `None` for a statement that writes
    /// each token (a `rename`, a text edit) or names a whole thing.
    pub(crate) fn writes(&self, op: &Op, (made, removed): (&[At], &[At]), sites: usize) -> Option<(Vec<bool>, Vec<bool>)> {
        let written = Written::of(op);
        if written.all || Written::whole(op) {
            return None;
        }
        let new_texts: Vec<&str> = made.iter().map(|at| self.text_of(false, at)).collect();
        let old_texts: Vec<&str> = removed.iter().map(|at| self.text_of(true, at)).collect();
        let (new, old) = Census::written((&new_texts, &old_texts), &written, sites);
        Some((self.bracketed(made, &new, false), self.bracketed(removed, &old, true)))
    }

    /// For each token of a side, true when the text writes it. A close bracket follows its open
    /// bracket: the text writes it when it writes the open bracket, so a run `…` in brackets
    /// holds whole token trees.
    fn bracketed(&self, all: &[At], written: &BTreeSet<usize>, old: bool) -> Vec<bool> {
        let index: BTreeMap<&At, usize> = all.iter().enumerate().map(|(k, at)| (at, k)).collect();
        let closes: BTreeSet<usize> = written
            .iter()
            .filter_map(|k| {
                let (file, i) = &all[*k];
                let tokens = &self.source(old, file)?.tokens;
                let end = *tokens.tree_end.get(*i)?;
                (end > i + 1 && tokens.is_close(end - 1))
                    .then(|| index.get(&(file.clone(), end - 1)).copied())
                    .flatten()
            })
            .collect();
        let close = |(file, i): &At| self.source(old, file).is_some_and(|src| src.tokens.is_close(*i));
        (0..all.len())
            .map(|k| if close(&all[k]) { closes.contains(&k) } else { written.contains(&k) })
            .collect()
    }

    /// The changed lines of the Rust files (by a line diff of each file and its new path), and
    /// the set of them: (true for the old side, the file, the line from 1).
    fn changed_lines(&self) -> ((usize, usize), BTreeSet<Line>) {
        let (old, new) = self.trees;
        let back: BTreeMap<&str, &str> = self.pairs.renames.iter().map(|(from, to)| (to.as_str(), from.as_str())).collect();
        let to: BTreeMap<&str, &str> = self.pairs.renames.iter().map(|(from, to)| (from.as_str(), to.as_str())).collect();
        let rust = |path: &&String| std::path::Path::new(path.as_str()).extension().is_some_and(|ext| ext == "rs");
        let news = new
            .texts
            .keys()
            .filter(rust)
            .map(|path| (back.get(path.as_str()).copied().unwrap_or(path.as_str()), path.as_str()));
        let gone = old
            .texts
            .keys()
            .filter(rust)
            .filter(|path| !to.contains_key(path.as_str()) && !new.texts.contains_key(*path));
        let pairs: Vec<(&str, &str)> = news.chain(gone.map(|path| (path.as_str(), path.as_str()))).collect();
        let lines: BTreeSet<Line> = pairs
            .iter()
            .flat_map(|(from, to)| {
                let (a, b) = (old.text(from).unwrap_or_default(), new.text(to).unwrap_or_default());
                let diff = if a == b {
                    TextDiff {
                        old: Vec::new(),
                        new: Vec::new(),
                    }
                } else {
                    TextDiff::of(a, b)
                };
                let olds = diff
                    .old
                    .into_iter()
                    .enumerate()
                    .filter(|(_, changed)| *changed)
                    .map(|(k, _)| (true, from.to_string(), k + 1));
                let news = diff
                    .new
                    .into_iter()
                    .enumerate()
                    .filter(|(_, changed)| *changed)
                    .map(|(k, _)| (false, to.to_string(), k + 1));
                olds.chain(news).collect::<Vec<_>>()
            })
            .collect();
        let old_count = lines.iter().filter(|(old, ..)| *old).count();
        ((old_count, lines.len() - old_count), lines)
    }
}

/// The longest common run of two lists of token texts.
pub(crate) struct Align;

impl Align {
    fn ids<'t>(texts: &[&'t str], ids: &mut BTreeMap<&'t str, usize>) -> Vec<usize> {
        texts
            .iter()
            .map(|text| {
                let next = ids.len();
                *ids.entry(text).or_insert(next)
            })
            .collect()
    }

    /// The pairs of indexes of one longest common run of two lists.
    pub(crate) fn pairs(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
        let mut ids = BTreeMap::new();
        let (a, b) = (Align::ids(a, &mut ids), Align::ids(b, &mut ids));
        TextDiff::matched_by(&a, &b, |_, _| true)
    }

    /// True for a word: a name, a keyword, a lifetime, or a literal.
    pub(crate) fn word(text: &str) -> bool {
        text.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '"' || c == '\'')
    }

    /// The indexes of the tokens of `all` that one longest common run with `text` pairs.
    pub(crate) fn paired(all: &[&str], text: &[String]) -> BTreeSet<usize> {
        let text: Vec<&str> = text.iter().map(String::as_str).collect();
        Align::pairs(all, &text).into_iter().map(|(k, _)| k).collect()
    }
}

impl Written {
    /// The tokens of a block outside its holes.
    fn tokens(block: &Block) -> Vec<String> {
        let pattern = Pattern::parse(&block.text, Holes::Text);
        let elems = pattern.map_or_else(|_| Vec::new(), |pattern| pattern.elems);
        elems
            .into_iter()
            .filter_map(|elem| match elem {
                Elem::Tok(text) => Some(text),
                Elem::Hole(..) | Elem::Run(_) => None,
            })
            .collect()
    }

    /// The tokens of a side, once for each site.
    fn repeat(tokens: &[String], sites: usize) -> Vec<String> {
        std::iter::repeat_n(tokens, sites).flatten().cloned().collect()
    }

    fn words(text: &str) -> Vec<String> {
        Source::parse(text).tokens.toks.into_iter().map(|tok| tok.text).collect()
    }

    fn of(op: &Op) -> Written {
        let sides = |old: Option<&Block>, new: Option<&Block>| Written {
            old: old.map_or_else(Vec::new, Written::tokens),
            new: new.map_or_else(Vec::new, Written::tokens),
            all: false,
        };
        match op {
            Op::Replace { old, new, .. } | Op::Rewrite { old, new, .. } | Op::Wrap { old, new, .. } => sides(Some(old), Some(new)),
            Op::Extract { old, call, .. } => sides(Some(old), Some(call)),
            Op::ExtractLet { old, call, name, .. } => {
                let mut written = sides(Some(old), Some(call));
                written.new.extend(Written::words(&format!("let mut {name} = ;")));
                written
            }
            Op::Remove { old, .. } | Op::Move { old, .. } => sides(Some(old), None),
            Op::Inline { site, .. } => sides(Some(site), None),
            Op::Add { new, .. } => sides(None, Some(new)),
            Op::AddItem(name, _) | Op::ReplaceItem(name) | Op::RemoveItem(name) => Written {
                old: Written::words(&name.name),
                new: Written::words(&name.name),
                all: false,
            },
            Op::Rename { .. } | Op::Text { .. } | Op::Comment { .. } | Op::MoveComment { .. } => Written {
                old: Vec::new(),
                new: Vec::new(),
                all: true,
            },
            _ => sides(None, None),
        }
    }

    /// True for a statement that names a whole new or removed item or file.
    fn whole(op: &Op) -> bool {
        matches!(op, Op::AddItem(..) | Op::RemoveItem(_) | Op::AddFile { .. } | Op::RemoveFile(_))
    }

    /// The kind of a statement, as a short text.
    pub(crate) fn kind(op: &Op) -> &'static str {
        match op {
            Op::Replace { .. } => "replace {}",
            Op::Rewrite { .. } => "rewrite",
            Op::ReplaceItem(_) => "replace item",
            Op::Remove { .. } => "remove {}",
            Op::RemoveItem(_) => "remove item",
            Op::Add { .. } => "add {}",
            Op::AddItem(..) => "add item",
            Op::Move { .. } | Op::MoveInto { .. } => "move",
            Op::Extract { .. } | Op::ExtractLet { .. } => "extract",
            Op::Wrap { .. } => "wrap",
            Op::Inline { .. } | Op::InlineLet(_) => "inline",
            Op::Doc(_) => "doc",
            Op::Copy { .. } => "copy",
            Op::Text { .. } | Op::Comment { .. } | Op::MoveComment { .. } => "text",
            Op::Rename { .. } => "rename",
            Op::AddFile { .. } => "add file",
            Op::RemoveFile(_) => "remove file",
            _ => "file",
        }
    }
}

impl HiddenKind {
    fn of(op: &Op) -> HiddenKind {
        match op {
            Op::Replace { .. } | Op::Rewrite { .. } | Op::ReplaceItem(_) => HiddenKind::EditNewSide,
            Op::Add { .. } => HiddenKind::AddRun,
            Op::Move { .. }
            | Op::MoveInto { .. }
            | Op::Extract { .. }
            | Op::ExtractLet { .. }
            | Op::Wrap { .. }
            | Op::Inline { .. }
            | Op::InlineLet(_)
            | Op::Copy { .. }
            | Op::Rename { .. } => HiddenKind::Carried,
            Op::Doc(_) | Op::Text { .. } | Op::Comment { .. } | Op::MoveComment { .. } => HiddenKind::Doc,
            _ => HiddenKind::Other,
        }
    }

    /// The short name of the kind in the output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            HiddenKind::EditNewSide => "a-edit-new-side",
            HiddenKind::AddRun => "b-add-run",
            HiddenKind::Carried => "c-carried",
            HiddenKind::Doc => "doc",
            HiddenKind::WholeItem => "whole-item",
            HiddenKind::Other => "other",
        }
    }
}
