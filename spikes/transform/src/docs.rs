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
    /// The edits of `doc KIND NAME`.
    pub(crate) fn doc(&self, id: usize, name: &ScopeName, ctx: &[Place]) -> Result<Done, String> {
        let item = self.one_item(name, ctx)?;
        let (new, scope) = self.src(&item, Side::New).ok_or("the new tree has no such file")?;
        let wide = Scope { owned: false, ..scope };
        let news = Eval::items(new, &wide, name);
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
        let (od, nd) = (old.item_docs((item.old.lo, item.old.hi)), new.item_docs((twin.lo, twin.hi)));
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
            .map(|a| Eval::cut(&item, (old.tokens.toks[od[a]].start, line_end(od[a])), id));
        let first = old.lead(item.old.lo);
        let point = |b: usize| {
            let before = kept.iter().rev().find(|(_, k)| *k < b);
            before.map_or(first, |(a, _)| line_end(od[*a]))
        };
        let adds = (0..nd.len()).filter(|b| !kept.iter().any(|(_, k)| k == b)).map(|b| {
            let parts = vec![Part::Text(format!("{}\n", new_lines[b]))];
            Eval::insert(&item, point(b), (parts, Some(Edit::node_order(nd[b])), None), id)
        });
        let edits = cuts.chain(adds).collect();
        Ok((edits, vec![self.site_line(&item, Side::Old, item.old.lo)]))
    }
}
