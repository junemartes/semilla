//! The index of a checked intent: the files of the two trees, their declarations, and the
//! statements that change each of them.

mod declarations;
mod project;
mod statements;

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::methodflow::ProjectFlow;
use semilla_syntax::rs::{AstNode, SyntaxKind, SyntaxToken, ast};

use crate::Verdict;
use crate::elems::{El, Els};
use crate::pairs::{At, Kind, Pairs};
use crate::source::Source;
use crate::trace::{Carry, Prov};

type Span = (usize, usize);
type Owners = BTreeSet<usize>;

impl Verdict<'_> {
    /// Complete a review with the untouched files of the same two trees.
    pub fn index_project(&self, project: &mut ProjectFlow) {
        self.mapping.old.index_project(self.mapping.new, project);
    }

    /// The declarations of the edited files. Files outside replay enter only the interactive
    /// review. No index is available when the full replay fails.
    #[must_use]
    pub fn project(&self) -> Option<ProjectFlow> {
        if !self.accepted() {
            return None;
        }
        let view = self.view()?;
        let items = view.pairs.declarations(&view.pairs.functions());
        Some(ProjectFlow {
            statement_files: view.statement_files(&items),
            moved_files: view.pairs.renames.clone(),
            items,
        })
    }
}

/// A function with a body.
struct Function<'a> {
    file: &'a str,
    /// The element of the function in its file.
    item: usize,
    /// The token `fn`.
    anchor: usize,
    /// The braces of the body.
    braces: Span,
}

impl<'a> Function<'a> {
    fn of(file: &'a str, src: &Source, item: usize, el: &El) -> Option<Self> {
        let function = ast::Fn::cast(el.node.clone()?)?;
        let body = function.body()?.stmt_list()?;
        let token = |token: SyntaxToken| src.tok_range(&token.into()).0;
        Some(Self {
            file,
            item,
            anchor: token(function.fn_token()?),
            braces: (token(body.l_curly_token()?), token(body.r_curly_token()?)),
        })
    }

    fn at(&self) -> At {
        (self.file.to_owned(), self.item)
    }
}

impl Pairs {
    /// The files whose text differs between the two trees, on one side.
    fn edited(&self, old: bool) -> impl Iterator<Item = (&str, &Els, &Source)> {
        let map = &self.map;
        let (files, sources, other) = if old {
            (&self.old_els, &map.old, &map.new)
        } else {
            (&self.new_els, &map.new, &map.old)
        };
        files.iter().filter_map(move |(file, els)| {
            let src = &sources[file];
            let edited = other.get(file).is_none_or(|peer| peer.tokens.text != src.tokens.text);
            edited.then_some((file.as_str(), els, src))
        })
    }

    fn bodies(&self, old: bool) -> impl Iterator<Item = Function<'_>> {
        self.edited(old).flat_map(|(file, els, src)| {
            let functions = els.list.iter().enumerate();
            functions.filter_map(move |(item, el)| Function::of(file, src, item, el))
        })
    }

    /// The checked one-to-one item pair can survive a rewrite of the entire
    /// signature. Copies have a new body and keep the original method intact.
    fn method_pairs(&self) -> BTreeMap<(&str, usize), (&str, usize)> {
        self.records
            .iter()
            .filter(|record| record.kind != Kind::Copied)
            .filter_map(|record| {
                let ([(old, i)], [(new, j)]) = (record.old.as_slice(), record.new.as_slice()) else {
                    return None;
                };
                let left = &self.old_els[old].list[*i];
                let right = &self.new_els[new].list[*j];
                let anchor = |src: &Source, el: &crate::elems::El| {
                    let keyword = ast::Fn::cast(el.node.clone()?)?.fn_token()?;
                    Some(src.tok_range(&keyword.into()).0)
                };
                (left.kind == SyntaxKind::FN && right.kind == SyntaxKind::FN).then_some(())?;
                Some((
                    (old.as_str(), anchor(&self.map.old[old], left)?),
                    (new.as_str(), anchor(&self.map.new[new], right)?),
                ))
            })
            .collect()
    }

    /// A move can rewrite the fn token and split an item into several
    /// records. Require both braces to come from the same move of a body.
    fn moved_body(&self, function: &Function<'_>) -> Option<(&str, Span)> {
        let (open, close) = function.braces;
        let sources = &self.map.toks[function.file].0;
        let origin = |index: usize| match &sources[index] {
            Prov::Old {
                file,
                index,
                carry: Carry::Move(id),
            } => Some((file.as_str(), *index, id)),
            _ => None,
        };
        let (file, first, id) = origin(open)?;
        let (other, last, owner) = origin(close)?;
        (file == other && id == owner).then_some((file, (first, last)))
    }

    /// The new function of each old function: the image of its token `fn`, or its checked pair, or
    /// the move of its body.
    fn functions(&self) -> BTreeMap<At, At> {
        let links = self.method_pairs();
        let mut after: BTreeMap<_, _> = self.bodies(false).map(|function| ((function.file, function.anchor), function)).collect();
        let moved: BTreeMap<_, _> = after
            .iter()
            .filter_map(|(&key, function)| Some((self.moved_body(function)?, key)))
            .collect();
        self.bodies(true)
            .filter_map(|before| {
                let image = self.map.images[before.file].0[before.anchor].as_ref();
                let key = image
                    .map(|(file, i)| (file.as_str(), *i))
                    .or_else(|| links.get(&(before.file, before.anchor)).copied())
                    .or_else(|| moved.get(&(before.file, before.braces)).copied())?;
                Some((before.at(), after.remove(&key)?.at()))
            })
            .collect()
    }
}
