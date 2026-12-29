//! The statement `doc KIND NAME`: the doc lines above an item become the doc lines of the
//! item of that name in the new tree.
//!
//! The tool pairs the old and the new doc lines by equal text in order (the longest common
//! run), so the statement is never coarse: each equal line is kept, each other old line goes
//! away, and each other new line goes in after the kept line before it.

use std::collections::BTreeSet;

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval};
use crate::intent::ScopeName;
use crate::lex::Class;
use crate::ops::Side;
use crate::pairs::Lcs;
use crate::scope::{Place, Scope};
use crate::source::Source;
use semilla_syntax::lang::{Docs, marks};
use semilla_syntax::rs::{NodeOrToken, SyntaxKind, SyntaxNode};

impl Source {
    /// The docs and the outer attributes at the start of a node, in order: each doc comment
    /// token and each attribute `#[…]` as a token range.
    pub(crate) fn head_elems(&self, (lo, hi): (usize, usize)) -> Vec<(usize, usize)> {
        let toks = &self.tokens.toks;
        let attr = |at: usize| toks[at].text == "#" && toks.get(at + 1).is_some_and(|tok| tok.text == "[");
        let next = |&(_, at): &(usize, usize)| match toks.get(at).filter(|_| at < hi)?.class {
            Class::Doc => Some((at, at + 1)),
            _ if attr(at) => Some((at, self.tokens.tree_end[at + 1])),
            _ => None,
        };
        std::iter::successors(Some((lo, lo)), next).skip(1).collect()
    }

    /// The outer doc comment tokens of an item: before its first token that is no doc comment
    /// and no attribute.
    fn item_docs(&self, range: (usize, usize)) -> Vec<usize> {
        let toks = &self.tokens.toks;
        let outer = |at: &usize| toks[*at].class == Class::Doc && !toks[*at].text.starts_with("//!") && !toks[*at].text.starts_with("/*!");
        self.head_elems(range).into_iter().map(|(at, _)| at).filter(outer).collect()
    }

    /// File-level doc comments and inner attributes in source order. The attributes anchor
    /// the doc comments on either side while other statements own changes to the attributes.
    fn file_docs(&self) -> Vec<usize> {
        let next = |&(_, at): &(usize, usize)| {
            let tok = self.tokens.toks.get(at)?;
            if tok.class == Class::Doc && (tok.text.starts_with("//!") || tok.text.starts_with("/*!")) {
                Some((at, at + 1))
            } else {
                self.inner_attr_end(at).map(|end| (at, end))
            }
        };
        std::iter::successors(Some((0, 0)), next).skip(1).map(|(at, _)| at).collect()
    }

    fn inner_attr_end(&self, at: usize) -> Option<usize> {
        let head = self.tokens.toks.get(at..at + 3)?;
        (head[0].text == "#" && head[1].text == "!" && head[2].text == "[").then(|| self.tokens.tree_end[at + 2])
    }

    /// The first byte after the doc or attribute and its line ending, up to the next token.
    fn after_doc(&self, at: usize) -> usize {
        let hi = self.inner_attr_end(at).unwrap_or(at + 1);
        let end = self.tokens.toks[hi - 1].end;
        let next = self.tokens.bytes(hi, hi).0;
        self.tokens.text[end..next].find('\n').map_or(next, |k| end + k + 1)
    }
}

/// The place of a docstring: the token of the string when there is one, and the byte where a
/// new one goes.
type DocPlace = (Option<usize>, usize);

impl Source {
    /// The docstring of a Python item with the token range `item`, or of the file: the string
    /// that is the first statement of its body. `None` when the item has no body.
    fn docstring_place(&self, item: Option<(usize, usize)>) -> Option<DocPlace> {
        let toks = &self.tokens.toks;
        let body = [SyntaxKind::BLOCK_EXPR, SyntaxKind::ASSOC_ITEM_LIST];
        let (first, point) = match item {
            Some(range) => {
                let node = self.nodes_of(range).iter().find(|node| Source::is_item(node))?;
                let block = node.children().find(|child| body.contains(&child.kind()))?;
                let open = self.tok_range(&NodeOrToken::Node(block)).0;
                (open + 1, toks.get(open)?.end)
            }
            // The comments at the top (`#!`, the license) stay above the docstring.
            None => (0, toks.first().map_or(self.tokens.text.len(), |tok| tok.start)),
        };
        let string = toks
            .get(first)
            .is_some_and(|tok| tok.class == Class::Word && tok.text.ends_with(['"', '\'']));
        let alone = toks.get(first + 1).is_none_or(|next| matches!(next.text.as_str(), ";" | "}"));
        Some(((string && alone).then_some(first), point))
    }

    /// The first line of the doc text of the item with the token range `item`: of its docstring
    /// in Python, and of the doc comment at its start in the other languages.
    pub(crate) fn first_doc(&self, item: (usize, usize)) -> Option<String> {
        let text = self.lang.comments().docs == Docs::Text;
        let at = if text { self.docstring_place(Some(item))?.0? } else { item.0 };
        let tok = self.tokens.toks.get(at).filter(|tok| text || tok.class == Class::Doc)?;
        let edge = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '*' | '/' | '!');
        let doc = tok.text.trim_start_matches(|c: char| c.is_ascii_alphabetic() && text);
        doc.lines()
            .map(|line| line.trim_matches(edge))
            .find(|line| !line.is_empty())
            .map(str::to_string)
    }

    /// True if token `at` is a doc text: a doc comment, or a string of Python that is a
    /// statement. The `{` of a set (`{"a"}`) is code, and the one of a block is a mark.
    fn is_doc_text(&self, at: usize) -> bool {
        let toks = &self.tokens.toks;
        let text = |k: Option<usize>| k.and_then(|k| toks.get(k)).map_or(";", |tok| tok.text.as_str());
        let set = || at.checked_sub(1).is_some_and(|k| toks[k].text == "{" && !self.tokens.is_mark(k));
        let alone = || matches!(text(at.checked_sub(1)), ";" | "{" | "}") && matches!(text(Some(at + 1)), ";" | "}") && !set();
        toks[at].class == Class::Doc || (self.lang.comments().docs == Docs::Text && toks[at].text.ends_with(['"', '\'']) && alone())
    }

    /// The byte ranges of the docstrings of Python.
    pub(crate) fn docstrings(&self) -> Vec<(usize, usize)> {
        if self.lang.comments().docs != Docs::Text {
            return Vec::new();
        }
        let toks = self.tokens.toks.iter().enumerate();
        toks.filter(|(at, _)| self.is_doc_text(*at))
            .map(|(_, tok)| (tok.start, tok.end))
            .collect()
    }

    /// The lines of the doc texts with more than one line in a token range: the `/** … */`
    /// comments of JavaScript and the docstrings of Python.
    pub(crate) fn doc_lines(&self, (lo, hi): (usize, usize)) -> BTreeSet<usize> {
        let toks = &self.tokens.toks;
        let lines = |k: usize| self.tokens.line(toks[k].start)..=self.tokens.line(toks[k].end - 1);
        (lo..hi)
            .filter(|at| self.is_doc_text(*at))
            .map(lines)
            .filter(|lines| lines.start() < lines.end())
            .flatten()
            .collect()
    }
}

impl Eval<'_> {
    /// The edit that makes the old docstring of an item the new one.
    fn docstring_edit(
        &self,
        id: usize,
        (item, new): (&Place, &Source),
        ((old_at, point), (new_at, _)): (DocPlace, DocPlace),
        (name, site): (&ScopeName, usize),
    ) -> Result<Done, String> {
        let old = self.old_src(item);
        let toks = &old.tokens.toks;
        let text = new_at
            .map(|at| &new.tokens.toks[at])
            .map(|tok| (&tok.text, new.tokens.text[tok.start..tok.end].to_string()));
        let edit = match (old_at, text) {
            (Some(a), Some((read, _))) if toks[a].text == *read => None,
            (None, None) => None,
            (Some(a), Some((_, text))) => Some(Edit {
                parts: vec![Part::Text(text)],
                ..Eval::cut(item, (toks[a].start, toks[a].end), id)
            }),
            // The end of the statement goes with the string.
            (Some(a), None) => Some(Eval::cut(
                item,
                (
                    toks[a].start,
                    toks.get(a + 1).filter(|tok| tok.text == ";").map_or(toks[a].end, |tok| tok.end),
                ),
                id,
            )),
            (None, Some((_, text))) => {
                let parts = vec![Part::Text(format!("\n{text}{}\n", marks::END))];
                Some(Eval::insert(item, point, (parts, new_at.map(Edit::node_order), None), id))
            }
        };
        let edit = edit.ok_or_else(|| format!("the doc lines of {} `{}` do not change", name.kind, name.name.trim()))?;
        Ok((vec![edit], vec![self.site_line(item, Side::Old, site)]))
    }

    /// The edits of `doc KIND NAME`, `doc variant NAME`, `doc field NAME`, and `doc file "P"`.
    pub(crate) fn doc(&self, id: usize, name: &ScopeName, ctx: &[Place]) -> Result<Done, String> {
        match name.kind.as_str() {
            "variant" | "field" => self.member_doc(id, name, ctx),
            "file" => self.file_doc(id, name),
            _ => self.item_doc(id, name, ctx),
        }
    }

    /// The doc lines of an item.
    fn item_doc(&self, id: usize, name: &ScopeName, ctx: &[Place]) -> Result<Done, String> {
        let item = self.one_item(name, ctx)?;
        name.picked("doc")?;
        let (new, scope) = self.new_side(&item)?;
        let wide = Scope { owned: false, ..scope };
        let news = Eval::items(new, &wide, &self.renamed(name).unwrap_or_else(|| name.clone()));
        // The node of a copy or a move with a new name is the item, by its old name too.
        let news = if news.is_empty() && item.new.is_some() && self.is_scope_item(&item, name) {
            vec![scope]
        } else {
            news
        };
        let [twin] = news.as_slice() else {
            return Err(format!(
                "the new tree has {} items `{} {}` here; one is needed",
                news.len(),
                name.kind,
                name.name.trim()
            ));
        };
        let old = self.old_src(&item);
        if old.lang.comments().docs == Docs::Text {
            let body = |src: &Source, range| {
                src.docstring_place(Some(range))
                    .ok_or_else(|| format!("{} `{}` has no body", name.kind, name.name.trim()))
            };
            let sides = (body(old, (item.old.lo, item.old.hi))?, body(new, (twin.lo, twin.hi))?);
            return self.docstring_edit(id, (&item, new), sides, (name, item.old.lo));
        }
        let lines = DocLines {
            old: old.item_docs((item.old.lo, item.old.hi)),
            new: new.item_docs((twin.lo, twin.hi)),
            first: old.lead(item.old.lo),
            site: item.old.lo,
        };
        self.doc_edits(id, (&item, new), &lines, name)
    }

    /// The doc lines of a variant or a field: the one node of that kind and name in the old
    /// scope, and the one node of the kind and of its name (after a `rename`) in the new scope.
    fn member_doc(&self, id: usize, name: &ScopeName, ctx: &[Place]) -> Result<Done, String> {
        let (kind_name, shown) = (&name.kind, name.name.trim());
        let (place, (lo, hi)) = self.one_member(name, ctx)?;
        let place = &place;
        let (new, scope) = self.new_side(place)?;
        let wanted = self.renamed(name).map_or_else(|| shown.to_string(), |to| to.name);
        let news = Eval::members(new, &Scope { owned: false, ..scope }, (kind_name, &wanted));
        let [(a, b)] = news.as_slice() else {
            return Err(format!("the new tree has {} {kind_name}s `{wanted}` here; one is needed", news.len()));
        };
        let old = self.old_src(place);
        let lines = DocLines {
            old: old.item_docs((lo, hi)),
            new: new.item_docs((*a, *b)),
            first: old.lead(lo),
            site: lo,
        };
        self.doc_edits(id, (place, new), &lines, name)
    }

    /// The old place and the token range of the one variant or field of a name in the scope
    /// (`doc variant A`, `remove field f in struct S`).
    pub(crate) fn one_member(&self, name: &ScopeName, ctx: &[Place]) -> Result<(Place, (usize, usize)), String> {
        let ctx = self.narrow(&name.within, ctx)?;
        let (kind_name, shown) = (&name.kind, name.name.trim());
        let olds: Vec<(&Place, (usize, usize))> = ctx
            .iter()
            .flat_map(|place| {
                Eval::members(self.old_src(place), &place.old, (kind_name, shown))
                    .into_iter()
                    .map(move |range| (place, range))
            })
            .collect();
        let [(place, range)] = olds.as_slice() else {
            return Err(format!(
                "the old tree has {} {kind_name}s `{shown}` in the scope; one is needed: name the scope after it, `{kind_name} {shown} in enum E`",
                olds.len()
            ));
        };
        Ok(((*place).clone(), *range))
    }

    /// The nodes of a kind and a name in a scope: the items, or the variants or the fields.
    pub(crate) fn named_nodes(src: &Source, scope: &Scope, name: &ScopeName) -> Vec<Scope> {
        if !crate::intent::MEMBER_KINDS.contains(&name.kind.as_str()) {
            return Eval::items(src, scope, name);
        }
        let members = Eval::members(src, scope, (&name.kind, name.name.trim()));
        members.into_iter().map(|(lo, hi)| Scope::of_range(src, lo, hi)).collect()
    }

    /// The token ranges of the variants (`kind` "variant") or the fields of a name in a scope.
    pub(crate) fn members(src: &Source, scope: &Scope, (kind, wanted): (&str, &str)) -> Vec<(usize, usize)> {
        let kind = if kind == "variant" {
            SyntaxKind::VARIANT
        } else {
            SyntaxKind::RECORD_FIELD
        };
        let is_named = |node: &SyntaxNode| node.children().any(|child| child.kind() == SyntaxKind::NAME && child.text() == wanted);
        src.root
            .descendants()
            .filter(|node| node.kind() == kind && is_named(node))
            .map(|node| src.tok_range(&NodeOrToken::Node(node)))
            .filter(|range| scope.holds(*range))
            .collect()
    }

    /// The inner doc lines (`//!`) at the top of a file: the docs of a crate or module root.
    fn file_doc(&self, id: usize, name: &ScopeName) -> Result<Done, String> {
        let place = self
            .file_place(&name.name)
            .ok_or_else(|| format!("no old source file \"{}\"", name.name))?;
        let new = self.new_src(&place).ok_or("the new tree has no such file")?;
        let old = self.old_src(&place);
        if let (Docs::Text, Some(a), Some(b)) = (old.lang.comments().docs, old.docstring_place(None), new.docstring_place(None)) {
            return self.docstring_edit(id, (&place, new), (a, b), (name, 0));
        }
        let lines = DocLines {
            old: self.old_src(&place).file_docs(),
            new: new.file_docs(),
            first: 0,
            site: 0,
        };
        self.doc_edits(id, (&place, new), &lines, name)
    }

    /// The edits that make the old doc lines the new doc lines: the lines pair by equal text
    /// in order; each other old line goes away, and each other new line goes in after the kept
    /// line before it, or at byte `first`.
    fn doc_edits(&self, id: usize, (item, new): (&Place, &Source), lines: &DocLines, name: &ScopeName) -> Result<Done, String> {
        let old = self.old_src(item);
        let (od, nd) = (&lines.old, &lines.new);
        let kept = lines.pairs(old, new);
        let cuts = (0..od.len())
            .filter(|a| old.tokens.toks[od[*a]].class == Class::Doc && !kept.iter().any(|(k, _)| k == a))
            .map(|a| Eval::cut(item, (old.tokens.toks[od[a]].start, old.after_doc(od[a])), id));
        let point = |b: usize| {
            let before = kept.iter().rev().find(|(_, k)| *k < b);
            before.map_or(lines.first, |(a, _)| old.after_doc(od[*a]))
        };
        let adds = (0..nd.len())
            .filter(|b| new.tokens.toks[nd[*b]].class == Class::Doc && !kept.iter().any(|(_, k)| k == b))
            .map(|b| {
                let parts = vec![Part::Text(format!("{}\n", new.tokens.toks[nd[b]].text.trim_end()))];
                Eval::insert(item, point(b), (parts, Some(Edit::node_order(nd[b])), None), id)
            });
        let edits: Vec<_> = cuts.chain(adds).collect();
        if edits.is_empty() {
            return Err(format!("the doc lines of {} `{}` do not change", name.kind, name.name.trim()));
        }
        Ok((edits, vec![self.site_line(item, Side::Old, lines.site)]))
    }
}

/// The old doc tokens, the new doc tokens, the byte of the old text where new lines go when
/// no old line is kept before them, and the old token of the site line.
struct DocLines {
    old: Vec<usize>,
    new: Vec<usize>,
    first: usize,
    site: usize,
}

impl DocLines {
    /// An inner attribute separates the documentation before it from the documentation after
    /// it. Matching attributes by name keeps this boundary when their argument changes.
    fn pairs(&self, old: &Source, new: &Source) -> Vec<(usize, usize)> {
        let attrs = |src: &Source, lines: &[usize]| {
            lines
                .iter()
                .enumerate()
                .filter(|(_, at)| src.inner_attr_end(**at).is_some())
                .map(|(i, at)| (i, *at))
                .collect::<Vec<_>>()
        };
        let left = attrs(old, &self.old);
        let right = attrs(new, &self.new);
        let anchors = Lcs {
            k: left.len(),
            m: right.len(),
        }
        .run(|a, b| old.tokens.toks[left[a].1 + 3].text == new.tokens.toks[right[b].1 + 3].text);
        let mut pairs = Vec::new();
        let mut start = (0, 0);
        let ends = anchors.into_iter().map(|(a, b)| (left[a].0, right[b].0));
        for (a, b) in ends.chain(std::iter::once((self.old.len(), self.new.len()))) {
            let run = Lcs {
                k: a - start.0,
                m: b - start.1,
            }
            .run(|i, j| {
                let x = &old.tokens.toks[self.old[start.0 + i]];
                let y = &new.tokens.toks[self.new[start.1 + j]];
                x.class == Class::Doc && x.text.trim_end() == y.text.trim_end()
            });
            pairs.extend(run.into_iter().map(|(i, j)| (start.0 + i, start.1 + j)));
            pairs.push((a, b));
            start = (a + 1, b + 1);
        }
        pairs.pop();
        pairs
    }
}
