//! The inventory: the nodes of the result tree and of the new tree that are not equal.
//!
//! The units are the items of a file, the items of an impl, a trait, or a module, and the
//! parts of an item with no inner item: the statements of a function body, the fields, and
//! the variants. Two units pair by their name (kind and name, or the tokens of an item with
//! no name) and by their order among the units with the same name. The inventory proposes no
//! pair of different names and no kind of edit.

use std::fmt::Write as _;

use semilla_syntax::rs::{AstNode, SyntaxKind, SyntaxNode, ast};

use crate::check::FileDiff;
use crate::files::Files;
use crate::scope::ItemScope;
use crate::source::Source;

/// One unit: its name in the form of a statement, its token range, and its inner units.
struct Unit {
    label: String,
    /// The name that pairs two units: the kind and the name, or all the tokens of an item
    /// with no name, with no spaces that count.
    key: String,
    lo: usize,
    hi: usize,
    items: Vec<Unit>,
    parts: Vec<(usize, usize)>,
}

/// The units of one source.
struct Units<'a> {
    src: &'a Source,
}

impl Units<'_> {
    fn of_list(&self, list: &SyntaxNode) -> Vec<Unit> {
        list.children()
            .filter(|node| ast::Item::can_cast(node.kind()) || ast::AssocItem::can_cast(node.kind()))
            .map(|node| self.unit(&node))
            .collect()
    }

    fn unit(&self, node: &SyntaxNode) -> Unit {
        let range = node.text_range();
        let (lo, hi) = self.src.tokens.range_of(range.start().into(), range.end().into());
        let item = ItemScope::of(self.src, node.clone());
        let label = item
            .as_ref()
            .map_or_else(|| format!("{{ {} }}", self.src.tokens.short(lo, hi, 12)), ItemScope::label);
        let key = item.map_or_else(
            || self.src.tokens.show(lo, hi),
            |item| format!("{} {}", item.kind, ItemScope::normal_name(item.kind, &item.name)),
        );
        let list = node
            .children()
            .find(|child| matches!(child.kind(), SyntaxKind::ITEM_LIST | SyntaxKind::ASSOC_ITEM_LIST));
        let items = list.map_or_else(Vec::new, |list| self.of_list(&list));
        let parts = if items.is_empty() { self.parts(node) } else { Vec::new() };
        Unit {
            label,
            key,
            lo,
            hi,
            items,
            parts,
        }
    }

    fn parts(&self, node: &SyntaxNode) -> Vec<(usize, usize)> {
        let body = ast::Fn::cast(node.clone())
            .and_then(|function| function.body())
            .and_then(|body| body.stmt_list())
            .map(|list| list.syntax().clone());
        let list = body.or_else(|| {
            node.descendants().find(|child| {
                matches!(
                    child.kind(),
                    SyntaxKind::RECORD_FIELD_LIST | SyntaxKind::VARIANT_LIST | SyntaxKind::TUPLE_FIELD_LIST
                )
            })
        });
        list.into_iter()
            .flat_map(|list| list.children().collect::<Vec<_>>())
            .map(|child| {
                let range = child.text_range();
                self.src.tokens.range_of(range.start().into(), range.end().into())
            })
            .filter(|(lo, hi)| hi > lo)
            .collect()
    }
}

/// The inventory of a result tree against the new tree.
pub(crate) struct Inventory<'a> {
    pub(crate) result: &'a Files,
    pub(crate) new: &'a Files,
    /// The name of the result tree in the output: "old" or "result".
    pub(crate) side: &'a str,
}

/// A part of a unit: the key that compares it, its line, and its text.
type Part = (String, usize, String);

/// A pair of sources of one file.
struct Pair<'a> {
    a: &'a Source,
    b: &'a Source,
    prefix: String,
    side: &'a str,
}

impl Inventory<'_> {
    /// The inventory text and the count of its entries.
    pub(crate) fn text(&self) -> (String, usize) {
        let mut out = String::new();
        let paths: std::collections::BTreeSet<&String> = self.result.texts.keys().chain(self.new.texts.keys()).collect();
        for path in paths {
            self.file(path, &mut out);
        }
        let count = out.lines().filter(|line| !line.starts_with(' ')).count();
        let _ = writeln!(out, "inventory: {count} entries");
        (out, count)
    }

    fn file(&self, path: &str, out: &mut String) {
        let (a, b) = (self.result.texts.get(path), self.new.texts.get(path));
        match (a, b) {
            (Some(a), Some(b)) if FileDiff::is_rust(path) && FileDiff::of(path, Some(a), Some(b)).is_some() => {
                let (a, b) = (Source::parse(a), Source::parse(b));
                let pair = Pair {
                    a: &a,
                    b: &b,
                    prefix: format!("file \"{path}\""),
                    side: self.side,
                };
                pair.lists(&Units { src: &a }.of_list(&a.root), &Units { src: &b }.of_list(&b.root), out);
                pair.header(
                    (0, a.tokens.toks.len(), &Units { src: &a }.of_list(&a.root)),
                    (0, b.tokens.toks.len(), &Units { src: &b }.of_list(&b.root)),
                    out,
                );
            }
            _ => {
                let diff = FileDiff::of(path, a, b);
                if let Some(diff) = &diff {
                    let _ = writeln!(out, "FILE \"{path}\": {diff}");
                }
            }
        }
    }
}

impl Pair<'_> {
    fn key(units: &[Unit], k: usize) -> (String, usize) {
        let key = &units[k].key;
        (key.clone(), units[..k].iter().filter(|unit| unit.key == *key).count())
    }

    fn lists(&self, a: &[Unit], b: &[Unit], out: &mut String) {
        let keys_b: Vec<_> = (0..b.len()).map(|k| Pair::key(b, k)).collect();
        let keys_a: Vec<_> = (0..a.len()).map(|k| Pair::key(a, k)).collect();
        keys_a
            .iter()
            .zip(a)
            .for_each(|(key, unit)| match keys_b.iter().position(|other| other == key) {
                Some(k) => self.unit(unit, &b[k], out),
                None => self.line(out, "NOT IN NEW", &unit.label, &self.lines_a(unit.lo, unit.hi)),
            });
        keys_b
            .iter()
            .zip(b)
            .filter(|(key, _)| !keys_a.contains(key))
            .for_each(|(_, unit)| self.line(out, "NEW, NOT MAPPED", &unit.label, &self.lines_b(unit.lo, unit.hi)));
    }

    fn line(&self, out: &mut String, what: &str, label: &str, lines: &str) {
        let _ = writeln!(out, "{what}: {} {label} ({lines})", self.prefix);
    }

    fn lines_a(&self, lo: usize, hi: usize) -> String {
        let (start, end) = self.a.tokens.bytes(lo, hi);
        format!("{} lines {}-{}", self.side, self.a.tokens.line(start), self.a.tokens.line(end))
    }

    fn lines_b(&self, lo: usize, hi: usize) -> String {
        let (start, end) = self.b.tokens.bytes(lo, hi);
        format!("new lines {}-{}", self.b.tokens.line(start), self.b.tokens.line(end))
    }

    /// True if token `i` is the end `,` of a list: the compare of the check does not count it.
    fn end_comma(src: &Source, i: usize) -> bool {
        let toks = &src.tokens.toks;
        toks[i].text == "," && toks.get(i + 1).is_some_and(|next| matches!(next.text.as_str(), ")" | "]" | "}"))
    }

    fn texts(src: &Source, (lo, hi): (usize, usize), skip: &[Unit]) -> Vec<String> {
        let keep = |i: &usize| !skip.iter().any(|unit| (unit.lo..unit.hi).contains(i));
        let (start, end) = src.tokens.bytes(lo, hi);
        let comments = src
            .tokens
            .comments
            .iter()
            .filter(|comment| {
                comment.start >= start
                    && comment.end <= end
                    && !skip
                        .iter()
                        .any(|unit| src.tokens.index_at(comment.start) >= unit.lo && src.tokens.index_at(comment.start) < unit.hi)
            })
            .map(|comment| comment.text.clone());
        (lo..hi)
            .filter(keep)
            .filter(|i| !Pair::end_comma(src, *i))
            .map(|i| src.tokens.toks[i].text.clone())
            .chain(comments)
            .collect()
    }

    fn unit(&self, a: &Unit, b: &Unit, out: &mut String) {
        if Pair::texts(self.a, (a.lo, a.hi), &[]) == Pair::texts(self.b, (b.lo, b.hi), &[]) {
            return;
        }
        let inner = Pair {
            a: self.a,
            b: self.b,
            prefix: format!("{} {}", self.prefix, a.label),
            side: self.side,
        };
        if a.items.is_empty() && b.items.is_empty() {
            self.leaf(a, b, out);
        } else {
            inner.lists(&a.items, &b.items, out);
            self.header((a.lo, a.hi, &a.items), (b.lo, b.hi, &b.items), out);
        }
    }

    fn header(&self, (a_lo, a_hi, a_items): (usize, usize, &[Unit]), (b_lo, b_hi, b_items): (usize, usize, &[Unit]), out: &mut String) {
        if Pair::texts(self.a, (a_lo, a_hi), a_items) != Pair::texts(self.b, (b_lo, b_hi), b_items) {
            let _ = writeln!(
                out,
                "CHANGED (outside its inner items): {} ({}; {})",
                self.prefix,
                self.lines_a(a_lo, a_hi),
                self.lines_b(b_lo, b_hi)
            );
        }
    }

    fn leaf(&self, a: &Unit, b: &Unit, out: &mut String) {
        self.line(
            out,
            "CHANGED",
            &a.label,
            &format!("{}; {}", self.lines_a(a.lo, a.hi), self.lines_b(b.lo, b.hi)),
        );
        // A part compares by its tokens, with no end `,`: the spaces and the separator of a
        // list do not count, as in the compare of the check.
        let show = |src: &Source, (lo, hi): (usize, usize)| {
            let end = if src.tokens.toks[hi - 1].text == "," { hi - 1 } else { hi };
            let key: Vec<&str> = src.tokens.toks[lo..end].iter().map(|tok| tok.text.as_str()).collect();
            (key.join("\u{0}"), src.tokens.line(src.tokens.bytes(lo, hi).0), src.tokens.pretty(lo, hi))
        };
        let parts_a: Vec<_> = a.parts.iter().map(|part| show(self.a, *part)).collect();
        let parts_b: Vec<_> = b.parts.iter().map(|part| show(self.b, *part)).collect();
        Pair::missing(&parts_a, &parts_b).for_each(|(_, line, text)| {
            let _ = writeln!(out, "    part not in new ({} line {line}): {{ {} }}", self.side, Pair::cut(text));
        });
        Pair::missing(&parts_b, &parts_a).for_each(|(_, line, text)| {
            let _ = writeln!(out, "    part not mapped (new line {line}): {{ {} }}", Pair::cut(text));
        });
        let same_parts = Pair::missing(&parts_a, &parts_b).next().is_none() && Pair::missing(&parts_b, &parts_a).next().is_none();
        if same_parts {
            self.first_difference(a, b, out);
        }
    }

    /// The first token that differs between two units with equal parts (a parameter, an
    /// attribute, a string, a doc), else the first plain comment that differs.
    fn first_difference(&self, a: &Unit, b: &Unit, out: &mut String) {
        let (ta, tb) = (Pair::texts(self.a, (a.lo, a.hi), &[]), Pair::texts(self.b, (b.lo, b.hi), &[]));
        let tokens = |src: &Source, unit: &Unit| -> Vec<(usize, String)> {
            let toks = &src.tokens.toks;
            (unit.lo..unit.hi)
                .filter(|i| !Pair::end_comma(src, *i))
                .map(|i| (src.tokens.line(toks[i].start), toks[i].text.clone()))
                .collect()
        };
        let (ka, kb) = (tokens(self.a, a), tokens(self.b, b));
        let at = ka.iter().zip(&kb).position(|(x, y)| x.1 != y.1).unwrap_or(ka.len().min(kb.len()));
        if at < ka.len().max(kb.len()) {
            let show = |side: &[(usize, String)], name: &str| {
                side.get(at).map_or_else(
                    || "the end".to_string(),
                    |(line, text)| format!("`{}` ({name} line {line})", Pair::cut(text)),
                )
            };
            let _ = writeln!(
                out,
                "    the first token that differs: {} has {}; new has {}",
                self.side,
                show(&ka, self.side),
                show(&kb, "new")
            );
            return;
        }
        if ta != tb {
            self.comment_note(a, b, out);
        }
    }

    /// The first plain comment that differs between two units with equal tokens.
    fn comment_note(&self, a: &Unit, b: &Unit, out: &mut String) {
        let comments = |src: &Source, (lo, hi): (usize, usize)| -> Vec<Part> {
            let (start, end) = src.tokens.bytes(lo, hi);
            src.tokens
                .comments
                .iter()
                .filter(|comment| comment.start >= start && comment.end <= end)
                .map(|comment| (comment.text.clone(), src.tokens.line(comment.start), comment.text.clone()))
                .collect()
        };
        let (ca, cb) = (comments(self.a, (a.lo, a.hi)), comments(self.b, (b.lo, b.hi)));
        let first_a = Pair::missing(&ca, &cb).next();
        let first_b = Pair::missing(&cb, &ca).next();
        let show = |found: Option<&Part>, side: &str| {
            found.map_or_else(
                || "none".to_string(),
                |(text, line, _)| format!("`{}` ({side} line {line})", Pair::cut(text)),
            )
        };
        let _ = writeln!(
            out,
            "    only plain comments differ: {} has {}; new has {} (a `comment` statement, or a comment in a pattern)",
            self.side,
            show(first_a, self.side),
            show(first_b, "new")
        );
    }

    /// The parts of `from` with no part of an equal key in `to`, counted as a multiset.
    fn missing<'p>(from: &'p [Part], to: &'p [Part]) -> impl Iterator<Item = &'p Part> {
        from.iter()
            .enumerate()
            .filter(move |(k, (key, _, _))| {
                let rank = from[..*k].iter().filter(|(other, _, _)| other == key).count();
                to.iter().filter(|(other, _, _)| other == key).count() <= rank
            })
            .map(|(_, part)| part)
    }

    fn cut(text: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        if chars.len() > 160 {
            format!("{} …", chars[..160].iter().collect::<String>())
        } else {
            text.to_string()
        }
    }
}
