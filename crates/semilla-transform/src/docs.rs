//! The statement `doc KIND NAME`: the doc lines above an item become the doc lines of the
//! item of that name in the new tree.
//!
//! The tool pairs the old and the new doc lines by equal text in order (the longest common
//! run), so the statement is never coarse: each equal line is kept, each other old line goes
//! away, and each other new line goes in after the kept line before it.

use crate::edits::{Edit, Part};
use crate::eval::{Done, Eval};
use crate::intent::ScopeName;
use crate::lex::Class;
use crate::ops::Side;
use crate::pairs::Lcs;
use crate::scope::{Place, Scope};
use crate::source::Source;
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
}

impl Eval<'_> {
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
        let place = self.file_place(&name.name).ok_or_else(|| format!("no old Rust file \"{}\"", name.name))?;
        let new = self.new_src(&place).ok_or("the new tree has no such file")?;
        let inner = |src: &Source| -> Vec<usize> {
            let toks = &src.tokens.toks;
            (0..toks.len())
                .take_while(|at| toks[*at].class == Class::Doc && toks[*at].text.starts_with("//!"))
                .collect()
        };
        let lines = DocLines {
            old: inner(self.old_src(&place)),
            new: inner(new),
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
        let text = |src: &Source, i: usize| src.tokens.toks[i].text.trim_end().to_string();
        let old_lines: Vec<String> = od.iter().map(|i| text(old, *i)).collect();
        let new_lines: Vec<String> = nd.iter().map(|i| text(new, *i)).collect();
        if old_lines == new_lines {
            return Err(format!("the doc lines of {} `{}` do not change", name.kind, name.name.trim()));
        }
        let kept = Lcs {
            k: old_lines.len(),
            m: new_lines.len(),
        }
        .run(|a, b| old_lines[a] == new_lines[b]);
        let line_end = |i: usize| {
            old.tokens.text[old.tokens.toks[i].end..]
                .find('\n')
                .map_or(old.tokens.text.len(), |k| old.tokens.toks[i].end + k + 1)
        };
        let cuts = (0..od.len())
            .filter(|a| !kept.iter().any(|(k, _)| k == a))
            .map(|a| Eval::cut(item, (old.tokens.toks[od[a]].start, line_end(od[a])), id));
        let point = |b: usize| {
            let before = kept.iter().rev().find(|(_, k)| *k < b);
            before.map_or(lines.first, |(a, _)| line_end(od[*a]))
        };
        let adds = (0..nd.len()).filter(|b| !kept.iter().any(|(_, k)| k == b)).map(|b| {
            let parts = vec![Part::Text(format!("{}\n", new_lines[b]))];
            Eval::insert(item, point(b), (parts, Some(Edit::node_order(nd[b])), None), id)
        });
        let edits = cuts.chain(adds).collect();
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
