//! An added item under the doc lines of the old item at its place.
//!
//! A doc line of the old tree whose token is in the new tree at the place that the statements
//! give is a kept token, never a written one. When a new item goes directly above an old item
//! that stays, and the new item's doc starts with the doc run of that old item, the run stays
//! at its lines: it becomes the first part of the doc of the new item, and the `add` writes only
//! the doc lines after it.

use std::collections::BTreeSet;

use crate::eval::Eval;
use crate::lex::Class;
use crate::pairs::{At, Kind, Pairs, Record};
use crate::scope::Place;
use crate::source::Source;
use semilla_syntax::rs::{NodeOrToken, SyntaxKind};

impl Source {
    /// The outer doc comment tokens that follow each other from token `at`.
    pub(crate) fn doc_run(&self, at: usize) -> Vec<usize> {
        let toks = &self.tokens.toks;
        let outer = |at: &usize| {
            toks.get(*at)
                .is_some_and(|tok| tok.class == Class::Doc && !tok.text.starts_with("//!") && !tok.text.starts_with("/*!"))
        };
        (at..toks.len()).take_while(outer).collect()
    }

    /// The trimmed texts of tokens `run`.
    fn run_texts(&self, run: &[usize]) -> Vec<&str> {
        run.iter().map(|at| self.tokens.toks[*at].text.trim_end()).collect()
    }

    /// The name of the outermost node that starts at token `at`, if it has a name.
    fn name_at(&self, at: usize) -> Option<String> {
        let (end, _) = self.nodes_at(at).iter().max_by_key(|(end, _)| *end).copied()?;
        let NodeOrToken::Node(node) = self.covering(at, end) else { return None };
        node.children()
            .find(|child| child.kind() == SyntaxKind::NAME)
            .map(|name| name.text().to_string())
    }
}

impl Eval<'_> {
    /// The place and the text of an added node (new tokens `lo..hi`, text `text` that starts at
    /// its first token) when the doc run of the old node at byte `point` is the head of its doc:
    /// the old node stays, no `doc` statement names it, the new doc of the added node starts
    /// with the old run, and the new tree does not have the run above the next node too. The
    /// node then goes after the old run, and its text starts after the run. Else the place and
    /// the text do not change.
    pub(crate) fn under_kept_docs(&self, place: &Place, point: usize, (new, lo, hi): (&Source, usize, usize), text: String) -> (usize, String) {
        let old = self.old_src(place);
        let at = old.tokens.index_at(point);
        let olds = old.doc_run(at);
        let news = new.doc_run(lo);
        let Some((&last, first)) = olds.last().zip(old.tokens.toks.get(at)) else {
            return (point, text);
        };
        let starts =
            old.tokens.text.get(point..first.start).is_some_and(|gap| gap.trim().is_empty()) && text.starts_with(new.tokens.toks[lo].text.trim_end());
        let head = news.len() >= olds.len() && new.run_texts(&news[..olds.len()]) == old.run_texts(&olds);
        let next = new.doc_run(hi);
        let twice = next.len() >= olds.len() && new.run_texts(&next[..olds.len()]) == old.run_texts(&olds);
        let named = old.name_at(at).is_some_and(|name| self.trees.doc_names.contains(&name));
        let after = lo + olds.len();
        if !starts || !head || twice || named || after >= hi || !self.owner_stays(place, point) {
            return (point, text);
        }
        let cut = new.tokens.toks[after].start - new.tokens.toks[lo].start;
        match (text.get(cut..), old.tokens.toks.get(last + 1)) {
            (Some(rest), Some(below)) => (below.start, rest.to_string()),
            _ => (point, text),
        }
    }
}

impl Pairs {
    /// A doc line that a move carries and an inner statement of the move changes is "moved"
    /// and changed: the inner statement writes its token again, so the old doc line has no
    /// image, but it is the one doc line that the statement removes inside the hole of the move,
    /// and the new doc line is the one doc line that the statement writes. Such a removed and
    /// added pair becomes one pair, by the move and the inner statement.
    pub(crate) fn moved_docs(&mut self) {
        let doc = |kind: SyntaxKind| matches!(kind, SyntaxKind::COMMENT | SyntaxKind::DOC_COMMENT);
        let lone = |kind: Kind, record: &Record| {
            let side = if kind == Kind::Removed { &record.old } else { &record.new };
            let els = if kind == Kind::Removed { &self.old_els } else { &self.new_els };
            let [(file, at)] = side.as_slice() else { return None };
            let [stmt] = record.stmts.iter().copied().collect::<Vec<_>>()[..] else {
                return None;
            };
            (record.kind == kind && doc(els[file].list[*at].kind)).then_some(((file.clone(), *at), stmt))
        };
        let removed: Vec<(usize, At, usize)> = (self.records.iter().enumerate())
            .filter_map(|(i, r)| lone(Kind::Removed, r).map(|(o, s)| (i, o, s)))
            .collect();
        let added: Vec<(usize, At, usize)> = (self.records.iter().enumerate())
            .filter_map(|(i, r)| lone(Kind::Added, r).map(|(f, s)| (i, f, s)))
            .collect();
        let one = |side: &[(usize, At, usize)], stmt: usize| {
            let mut hits = side.iter().filter(|(_, _, s)| *s == stmt);
            hits.next().filter(|_| hits.next().is_none()).cloned()
        };
        let mut gone = BTreeSet::new();
        for (i, o, stmt) in &removed {
            let Some(mover) = self.hole_stmt(o).filter(|mover| mover != stmt) else {
                continue;
            };
            let (Some(_), Some((j, f, _))) = (one(&removed, *stmt), one(&added, *stmt)) else {
                continue;
            };
            let mut record = Record::of(Kind::Moved, (vec![o.clone()], vec![f]), BTreeSet::from([mover, *stmt]));
            record.changed = true;
            record.own = true;
            self.records[*i] = record;
            gone.insert(j);
        }
        let mut k = 0;
        self.records.retain(|_| {
            k += 1;
            !gone.contains(&(k - 1))
        });
    }
}
